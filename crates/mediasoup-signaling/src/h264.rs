//! Port of h264-profile-level-id 2.3.3, the parts mediasoup-client's `ortc.matchCodecs`
//! uses: parsing a `profile-level-id`, comparing profiles, and the `profile-level-id` an
//! answer should carry. Parameters are the codec `parameters` objects as JSON.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    ConstrainedBaseline,
    Baseline,
    Main,
    ConstrainedHigh,
    High,
    PredictiveHigh444,
}

/// `level_idc` values; level 1b is 0, as in the library
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level(pub u8);

impl Level {
    pub const L1_B: Level = Level(0);
    pub const L1: Level = Level(10);
    pub const L1_1: Level = Level(11);
    pub const L3_1: Level = Level(31);

    const KNOWN: [u8; 16] = [
        10, 11, 12, 13, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileLevelId {
    pub profile: Profile,
    pub level: Level,
}

const DEFAULT: ProfileLevelId = ProfileLevelId {
    profile: Profile::ConstrainedBaseline,
    level: Level::L3_1,
};

/// a `profile_iop` pattern over 8 bits: `1` and `0` must match, `x` is either
fn bit_pattern_matches(pattern: &str, value: u8) -> bool {
    pattern.bytes().enumerate().all(|(index, bit)| {
        let set = value & (0x80 >> index) != 0;

        match bit {
            b'1' => set,
            b'0' => !set,
            _ => true,
        }
    })
}

const PROFILE_PATTERNS: [(u8, &str, Profile); 9] = [
    (0x42, "x1xx0000", Profile::ConstrainedBaseline),
    (0x4d, "1xxx0000", Profile::ConstrainedBaseline),
    (0x58, "11xx0000", Profile::ConstrainedBaseline),
    (0x42, "x0xx0000", Profile::Baseline),
    (0x58, "10xx0000", Profile::Baseline),
    (0x4d, "0x0x0000", Profile::Main),
    (0x64, "00000000", Profile::High),
    (0x64, "00001100", Profile::ConstrainedHigh),
    (0xf4, "00000000", Profile::PredictiveHigh444),
];

/// `parseInt(text, 16)`: the leading hex digits, or `None` (NaN) when there are none
fn parse_int_hex(text: &str) -> Option<u64> {
    let digits: String = text.chars().take_while(char::is_ascii_hexdigit).collect();

    if digits.is_empty() {
        return None;
    }

    // six characters at most, so it always fits
    u64::from_str_radix(&digits, 16).ok()
}

/// `parseProfileLevelId`: `None` unless `value` is a 6 character string naming a known
/// profile and level
pub fn parse_profile_level_id(value: &Value) -> Option<ProfileLevelId> {
    const CONSTRAINT_SET3_FLAG: u64 = 0x10;

    let text = value.as_str()?;

    if text.encode_utf16().count() != 6 {
        return None;
    }

    // NaN behaves as 0 in the bit operations below, and is not `=== 0`
    let numeric = parse_int_hex(text);

    if numeric == Some(0) {
        return None;
    }

    let numeric = numeric.unwrap_or(0);
    let level_idc = (numeric & 0xff) as u8;
    let profile_iop = ((numeric >> 8) & 0xff) as u8;
    let profile_idc = ((numeric >> 16) & 0xff) as u8;

    let level = if level_idc == Level::L1_1.0 {
        if u64::from(profile_iop) & CONSTRAINT_SET3_FLAG != 0 {
            Level::L1_B
        } else {
            Level::L1_1
        }
    } else if Level::KNOWN.contains(&level_idc) {
        Level(level_idc)
    } else {
        return None;
    };

    PROFILE_PATTERNS
        .iter()
        .find(|(idc, pattern, _)| *idc == profile_idc && bit_pattern_matches(pattern, profile_iop))
        .map(|(_, _, profile)| ProfileLevelId {
            profile: *profile,
            level,
        })
}

/// `profileLevelIdToString`
pub fn profile_level_id_to_string(id: ProfileLevelId) -> Option<String> {
    if id.level == Level::L1_B {
        return match id.profile {
            Profile::ConstrainedBaseline => Some("42f00b".into()),
            Profile::Baseline => Some("42100b".into()),
            Profile::Main => Some("4d100b".into()),
            _ => None,
        };
    }

    let profile_idc_iop = match id.profile {
        Profile::ConstrainedBaseline => "42e0",
        Profile::Baseline => "4200",
        Profile::Main => "4d00",
        Profile::ConstrainedHigh => "640c",
        Profile::High => "6400",
        Profile::PredictiveHigh444 => "f400",
    };

    Some(format!("{profile_idc_iop}{:02x}", id.level.0))
}

fn param<'a>(params: &'a Value, key: &str) -> Option<&'a Value> {
    params.get(key)
}

/// `parseSdpProfileLevelId`: the default (Constrained Baseline 3.1) when there is no
/// `profile-level-id`
pub fn parse_sdp_profile_level_id(params: &Value) -> Option<ProfileLevelId> {
    match param(params, "profile-level-id") {
        Some(value) if crate::js::truthy(Some(value)) => parse_profile_level_id(value),
        _ => Some(DEFAULT),
    }
}

/// `isSameProfile`
pub fn is_same_profile(params1: &Value, params2: &Value) -> bool {
    match (
        parse_sdp_profile_level_id(params1),
        parse_sdp_profile_level_id(params2),
    ) {
        (Some(first), Some(second)) => first.profile == second.profile,
        _ => false,
    }
}

fn is_less_level(a: Level, b: Level) -> bool {
    if a == Level::L1_B {
        return b != Level::L1 && b != Level::L1_B;
    }

    if b == Level::L1_B {
        return a != Level::L1;
    }

    a.0 < b.0
}

fn min_level(a: Level, b: Level) -> Level {
    if is_less_level(a, b) { a } else { b }
}

/// `isLevelAsymmetryAllowed`: `true`, `1` or `"1"`
fn is_level_asymmetry_allowed(params: &Value) -> bool {
    match param(params, "level-asymmetry-allowed") {
        Some(Value::Bool(true)) => true,
        Some(Value::Number(number)) => number.as_f64() == Some(1.0),
        Some(Value::String(text)) => text == "1",
        _ => false,
    }
}

/// why `generateProfileLevelIdStringForAnswer` throws
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerError;

/// `generateProfileLevelIdStringForAnswer`: the `profile-level-id` for an answer, `None`
/// when neither side has one, an error when either is invalid or the profiles differ
pub fn generate_profile_level_id_string_for_answer(
    local_supported_params: &Value,
    remote_offered_params: &Value,
) -> Result<Option<String>, AnswerError> {
    let has = |params: &Value| crate::js::truthy(param(params, "profile-level-id"));

    if !has(local_supported_params) && !has(remote_offered_params) {
        return Ok(None);
    }

    let local = parse_sdp_profile_level_id(local_supported_params).ok_or(AnswerError)?;
    let remote = parse_sdp_profile_level_id(remote_offered_params).ok_or(AnswerError)?;

    if local.profile != remote.profile {
        return Err(AnswerError);
    }

    let asymmetry_allowed = is_level_asymmetry_allowed(local_supported_params)
        && is_level_asymmetry_allowed(remote_offered_params);
    let level = if asymmetry_allowed {
        local.level
    } else {
        min_level(local.level, remote.level)
    };

    Ok(profile_level_id_to_string(ProfileLevelId {
        profile: local.profile,
        level,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(text: &str) -> Option<ProfileLevelId> {
        parse_profile_level_id(&json!(text))
    }

    // cases from h264-profile-level-id's own tests
    #[test]
    fn parses_profiles_and_levels() {
        assert_eq!(
            parse("42e01f"),
            Some(ProfileLevelId {
                profile: Profile::ConstrainedBaseline,
                level: Level(31)
            })
        );
        assert_eq!(parse("42f00b").map(|id| id.level), Some(Level::L1_B));
        assert_eq!(
            parse("42100b").map(|id| id.profile),
            Some(Profile::Baseline)
        );
        assert_eq!(parse("4d001f").map(|id| id.profile), Some(Profile::Main));
        assert_eq!(
            parse("640c2a").map(|id| id.profile),
            Some(Profile::ConstrainedHigh)
        );
        assert_eq!(parse("640032").map(|id| id.profile), Some(Profile::High));
        assert_eq!(
            parse("f4001f").map(|id| id.profile),
            Some(Profile::PredictiveHigh444)
        );
        assert_eq!(
            parse("58f01f").map(|id| id.profile),
            Some(Profile::ConstrainedBaseline)
        );
    }

    #[test]
    fn rejects_invalid() {
        for text in [
            "", " 42e01f", "4242e01f", "e01f", "gggggg", "000000", "42e011f", "42e000", "42e00f",
            "42e0ff", "418000", "47101f",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }

        assert_eq!(parse_profile_level_id(&json!(4_253_727)), None);
    }

    #[test]
    fn prints() {
        let print = |text: &str| profile_level_id_to_string(parse(text).unwrap());

        assert_eq!(print("42e01f").as_deref(), Some("42e01f"));
        assert_eq!(print("42101f").as_deref(), Some("42001f"));
        assert_eq!(print("4d001f").as_deref(), Some("4d001f"));
        assert_eq!(print("640c2a").as_deref(), Some("640c2a"));
        assert_eq!(print("42f00b").as_deref(), Some("42f00b"));
        assert_eq!(
            profile_level_id_to_string(ProfileLevelId {
                profile: Profile::High,
                level: Level::L1_B
            }),
            None
        );
    }

    #[test]
    fn answers() {
        let answer = |local: Value, remote: Value| {
            generate_profile_level_id_string_for_answer(&local, &remote)
        };

        assert_eq!(answer(json!({}), json!({})), Ok(None));
        assert_eq!(
            answer(json!({ "profile-level-id": "42e01f" }), json!({})),
            Ok(Some("42e01f".into()))
        );
        // without level asymmetry the lower level wins
        assert_eq!(
            answer(
                json!({ "profile-level-id": "42e015" }),
                json!({ "profile-level-id": "42e01f" })
            ),
            Ok(Some("42e015".into()))
        );
        // with it on both sides the local level stays
        assert_eq!(
            answer(
                json!({ "profile-level-id": "42e01f", "level-asymmetry-allowed": 1 }),
                json!({ "profile-level-id": "42e015", "level-asymmetry-allowed": "1" })
            ),
            Ok(Some("42e01f".into()))
        );
        assert_eq!(
            answer(
                json!({ "profile-level-id": "42e01f" }),
                json!({ "profile-level-id": "640c2a" })
            ),
            Err(AnswerError)
        );
    }
}
