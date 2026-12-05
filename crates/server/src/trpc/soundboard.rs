//! Server-owned soundboard catalog. Store bounded mono PCM in SQLite so item
//! replacement and removal commit atomically with their audio.
use super::{Session, TrpcError, error::invariant};
use crate::permissions;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, TrpcError>;

const MAX_WAV_BYTES: usize = 1_048_576;
const RATE: usize = 48_000;
const MAX_SECONDS: usize = 5;
const MAX_ITEMS: i64 = 24;

#[derive(Deserialize)]
pub struct ItemId {
    id: String,
}

#[derive(Deserialize)]
pub struct ItemInput {
    id: Option<String>,
    name: String,
    wav: String,
}

async fn authorize(session: &Session) -> Result<()> {
    permissions::needs_permission(&session.state().pool, session.user.id, "MANAGE_SOUNDBOARD").await
}

pub async fn list(session: &Session) -> Result<Value> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM soundboard_items ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&session.state().pool)
            .await?;
    Ok(json!(
        rows.into_iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect::<Vec<_>>()
    ))
}

pub async fn save(session: &Session, input: ItemInput) -> Result<()> {
    authorize(session).await?;
    let name = input.name.trim();
    invariant(
        !name.is_empty() && name.chars().count() <= 48 && !name.chars().any(char::is_control),
        "BAD_REQUEST",
        "Enter a clip name of 1–48 characters.",
    )?;
    invariant(
        input.wav.len() <= MAX_WAV_BYTES.div_ceil(3) * 4,
        "BAD_REQUEST",
        "Choose a WAV file up to 1 MiB.",
    )?;
    let wav = STANDARD
        .decode(input.wav)
        .map_err(|_| TrpcError::new("BAD_REQUEST", "Invalid audio file."))?;
    let pcm = normalize_wav(&wav).ok_or_else(|| {
        TrpcError::new(
            "BAD_REQUEST",
            "Choose a 16-bit PCM WAV, mono or stereo, between 8 and 48 kHz and up to 5 seconds.",
        )
    })?;

    save_item(&session.state().pool, input.id, name, pcm).await
}

async fn save_item(
    pool: &sqlx::SqlitePool,
    id: Option<String>,
    name: &str,
    pcm: Vec<u8>,
) -> Result<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let already_uploaded = if let Some(ref id) = id {
        sqlx::query_scalar::<_, bool>("SELECT preset IS NULL FROM soundboard_items WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| TrpcError::new("NOT_FOUND", "Soundboard item not found."))?
    } else {
        false
    };
    if !already_uploaded {
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM soundboard_items WHERE preset IS NULL")
                .fetch_one(&mut *tx)
                .await?;
        invariant(
            count < MAX_ITEMS,
            "BAD_REQUEST",
            "The soundboard can hold up to 24 uploaded clips.",
        )?;
    }

    let audio_id = uuid::Uuid::now_v7().to_string();
    if let Some(id) = id {
        sqlx::query("UPDATE soundboard_items SET name = ?, preset = NULL, audio_id = ?, pcm = ? WHERE id = ?")
            .bind(name).bind(audio_id).bind(pcm).bind(id)
            .execute(&mut *tx).await?;
    } else {
        sqlx::query("INSERT INTO soundboard_items (id, name, audio_id, pcm) VALUES (?, ?, ?, ?)")
            .bind(uuid::Uuid::now_v7().to_string())
            .bind(name)
            .bind(audio_id)
            .bind(pcm)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn delete(session: &Session, input: ItemId) -> Result<()> {
    authorize(session).await?;
    delete_item(&session.state().pool, &input.id).await
}

async fn delete_item(pool: &sqlx::SqlitePool, id: &str) -> Result<()> {
    let deleted = sqlx::query("DELETE FROM soundboard_items WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    invariant(
        deleted.rows_affected() == 1,
        "NOT_FOUND",
        "Soundboard item not found.",
    )
}

pub async fn audio(session: &Session, input: ItemId) -> Result<Value> {
    let (runtime, channel_id) = super::voice::current_runtime(session).await?;
    invariant(
        runtime.user_ids().contains(&session.user.id),
        "FORBIDDEN",
        "Join a voice channel to hear soundboard audio.",
    )?;
    let pcm: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT pcm FROM soundboard_items WHERE audio_id = ?")
            .bind(input.id)
            .fetch_optional(&session.state().pool)
            .await?;
    invariant(
        session.voice_channel() == Some(channel_id),
        "FORBIDDEN",
        "You left the voice channel.",
    )?;
    let pcm =
        pcm.ok_or_else(|| TrpcError::new("NOT_FOUND", "Soundboard audio is no longer available."))?;
    Ok(json!(STANDARD.encode(pcm)))
}

fn normalize_wav(wav: &[u8]) -> Option<Vec<u8>> {
    if wav.len() > MAX_WAV_BYTES || wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let read_u16 = |bytes: &[u8]| Some(u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?));
    let read_u32 = |bytes: &[u8]| Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?));
    let declared = read_u32(wav.get(4..)?)?;
    let streaming = matches!(declared, 0 | u32::MAX);
    let end = if streaming {
        wav.len()
    } else {
        (declared as usize).checked_add(8)?
    };
    let mut remaining = wav.get(12..end)?;
    let (mut format, mut data) = (None, None);
    while remaining.len() >= 8 {
        let header = remaining.get(..4)?;
        let declared = read_u32(remaining.get(4..)?)?;
        let payload = remaining.get(8..)?;
        if header == b"data"
            && data.is_none()
            && (declared == u32::MAX || (declared == 0 && streaming))
        {
            data = Some(payload);
            break;
        }
        let size = declared as usize;
        let chunk = payload.get(..size)?;
        match header {
            b"fmt " if format.is_none() => format = Some(chunk),
            b"data" if data.is_none() => data = Some(chunk),
            _ => {}
        }
        let rest = payload.get(size..)?;
        remaining = if size % 2 == 1 && !rest.is_empty() {
            &rest[1..]
        } else {
            rest
        };
    }
    let format = format?;
    let channels = usize::from(read_u16(format.get(2..)?)?);
    let input_rate = read_u32(format.get(4..)?)? as usize;
    if read_u16(format)? != 1
        || !matches!(channels, 1 | 2)
        || !(8_000..=RATE).contains(&input_rate)
        || read_u16(format.get(14..)?)? != 16
        || usize::from(read_u16(format.get(12..)?)?) != 2 * channels
    {
        return None;
    }
    let data = data?;
    let stride = channels * 2;
    let frames = data.len() / stride;
    if frames == 0 || frames > input_rate * MAX_SECONDS || data.len() % stride != 0 {
        return None;
    }
    let output_frames = (frames * RATE).div_ceil(input_rate);
    let sample = |frame: usize| {
        data[frame * stride..(frame + 1) * stride]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i32::from(i16::from_le_bytes(*pair)))
            .sum::<i32>() as f32
            / channels as f32
    };
    // Leave about 6 dB of headroom for speech. Keep quieter clips at their
    // original level and give the sender and room the same stored signal.
    let peak = (0..frames)
        .map(|frame| sample(frame).abs())
        .fold(0.0_f32, f32::max);
    let gain = 16_384.0 / peak.max(16_384.0);
    let mut output = Vec::with_capacity(output_frames * 2);
    for frame in 0..output_frames {
        let position = frame * input_rate;
        let index = position / RATE;
        let fraction = (position % RATE) as f32 / RATE as f32;
        let value = sample(index);
        let next = sample((index + 1).min(frames - 1));
        output.extend_from_slice(
            &(((value + fraction * (next - value)) * gain).round() as i16).to_le_bytes(),
        );
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn soundboard_management_is_not_granted_to_members_by_default() {
        let pool = crate::db::memory().await;
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, last_login_at, created_at)
             VALUES (10, 'fixture-member', 'Fixture', 'unused', 0, 0);
             INSERT INTO user_roles (user_id, role_id, created_at) VALUES (10, 2, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            !permissions::user_can(&pool, 10, "MANAGE_SOUNDBOARD")
                .await
                .unwrap()
        );
        sqlx::query("INSERT INTO role_permissions (role_id, permission, created_at) VALUES (2, 'MANAGE_SOUNDBOARD', 0)")
            .execute(&pool).await.unwrap();
        assert!(
            permissions::user_can(&pool, 10, "MANAGE_SOUNDBOARD")
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn adds_replaces_and_removes_clips_without_leaving_old_audio() {
        let pool = crate::db::memory().await;
        save_item(&pool, None, "Custom", vec![1, 0]).await.unwrap();
        let (id, original): (String, String) =
            sqlx::query_as("SELECT id, audio_id FROM soundboard_items WHERE name = 'Custom'")
                .fetch_one(&pool)
                .await
                .unwrap();
        save_item(&pool, Some(id.clone()), "Replacement", vec![2, 0])
            .await
            .unwrap();
        let (current, pcm): (String, Vec<u8>) =
            sqlx::query_as("SELECT audio_id, pcm FROM soundboard_items WHERE id = ?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_ne!(current, original);
        assert_eq!(pcm, vec![2, 0]);
        save_item(&pool, Some("chime".into()), "New chime", vec![3, 0])
            .await
            .unwrap();
        let replaced: Option<String> =
            sqlx::query_scalar("SELECT preset FROM soundboard_items WHERE id = 'chime'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(replaced.is_none());
        delete_item(&pool, &id).await.unwrap();
        assert!(delete_item(&pool, &id).await.is_err());
    }

    const WAV: &[u8] = b"RIFF\x28\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x80\xbb\x00\x00\x00\x77\x01\x00\x02\x00\x10\x00data\x04\x00\x00\x00\x01\x00\xff\xff";

    #[tokio::test]
    async fn allows_twenty_four_uploads_in_addition_to_presets() {
        let pool = crate::db::memory().await;
        for _ in 0..MAX_ITEMS {
            save_item(&pool, None, "Custom", vec![1, 0]).await.unwrap();
        }
        assert!(
            save_item(&pool, None, "Overflow", vec![1, 0])
                .await
                .is_err()
        );
        assert!(
            save_item(&pool, Some("chime".into()), "Replace preset", vec![1, 0])
                .await
                .is_err()
        );
        let id: String =
            sqlx::query_scalar("SELECT id FROM soundboard_items WHERE preset IS NULL LIMIT 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        save_item(&pool, Some(id), "Replace upload", vec![2, 0])
            .await
            .unwrap();
    }

    #[test]
    fn accepts_streaming_sizes_and_a_final_unpadded_chunk() {
        for riff in [0_u32, u32::MAX] {
            for data in [0_u32, 4, u32::MAX] {
                let mut wav = WAV.to_vec();
                wav[4..8].copy_from_slice(&riff.to_le_bytes());
                wav[40..44].copy_from_slice(&data.to_le_bytes());
                assert_eq!(normalize_wav(&wav).as_deref(), Some(&WAV[44..]));
            }
        }
        for tail in [b"JUNK".as_slice(), b"JUNK\x01\x00\x00\x00x".as_slice()] {
            let mut wav = WAV.to_vec();
            wav.extend(tail);
            let size = wav.len() as u32 - 8;
            wav[4..8].copy_from_slice(&size.to_le_bytes());
            assert_eq!(normalize_wav(&wav).as_deref(), Some(&WAV[44..]));
        }
    }

    #[test]
    fn attenuates_full_scale_recordings() {
        let mut wav = WAV.to_vec();
        wav[44..46].copy_from_slice(&i16::MAX.to_le_bytes());
        let pcm = normalize_wav(&wav).unwrap();
        assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), 16_384);
    }

    #[test]
    fn accepts_short_pcm_and_rejects_malformed_audio() {
        let wav = WAV;
        assert_eq!(normalize_wav(wav).as_deref(), Some(&wav[44..]));
        for i in 0..wav.len() {
            assert!(normalize_wav(&wav[..i]).is_none());
        }
        let mut invalid = wav.to_vec();
        invalid[20] = 3;
        assert!(normalize_wav(&invalid).is_none());
        let mut invalid = wav.to_vec();
        invalid[34..36].copy_from_slice(&8_u16.to_le_bytes());
        assert!(normalize_wav(&invalid).is_none());
        let mut invalid = wav.to_vec();
        invalid[24..28].copy_from_slice(&96_000_u32.to_le_bytes());
        assert!(normalize_wav(&invalid).is_none());
        let mut too_long = wav.to_vec();
        too_long.resize(44 + 48_000 * 5 * 2 + 2, 0);
        let size = too_long.len() as u32;
        too_long[4..8].copy_from_slice(&(size - 8).to_le_bytes());
        too_long[40..44].copy_from_slice(&(size - 44).to_le_bytes());
        assert!(normalize_wav(&too_long).is_none());
    }
}
