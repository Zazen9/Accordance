//! Prototype B step 3, option b: shows a remote webcam or screen share in the Dioxus
//! desktop window by serving the latest decoded frame (packed I420) to the page from the
//! app's own origin (`/frame/latest`) and drawing it on a WebGL canvas, which converts it
//! to RGB on the GPU. The page reports what it displays once a second, printed here.
//!
//! `GDK_BACKEND=x11 cargo run -p app --example video_view -- [--account 1|2]`
//!
//! Something has to be sending: `tools/video-sender` or the React client.

use accordance_api::{ServerUrl, Session};
use dioxus::{
    desktop::{use_asset_handler, wry::http::Response},
    prelude::*,
};
use std::{collections::HashMap, sync::OnceLock};
use voice_engine::{AudioInput, AudioOutput, Voice, VoiceOptions};

/// the joined voice channel, for the asset handler
static VOICE: OnceLock<Voice> = OnceLock::new();

fn dev_env() -> HashMap<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );

    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn argument(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();

    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

async fn join() -> Result<String, String> {
    let env = dev_env();
    let account = argument("--account").unwrap_or_else(|| "1".into());
    let server_url =
        std::env::var("ACCORDANCE_TEST_URL").unwrap_or_else(|_| env["ACCORDANCE_TEST_URL"].clone());
    let server = ServerUrl::parse(&server_url)?;
    let token = accordance_api::login(
        &server,
        &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")],
        &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")],
    )
    .await
    .map_err(|e| e.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|e| e.to_string())?;
    let handshake = session.handshake().await.map_err(|e| e.to_string())?;
    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .map_err(|e| e.to_string())?;
    let channel = joined.voice_channels().next().ok_or("no voice channel")?;
    let voice = Voice::join(
        &session,
        channel.id,
        VoiceOptions {
            input: AudioInput::Tone {
                frequency_hz: 440.0,
            },
            output: AudioOutput::Silent,
            mic_muted: true,
            receive_video: true,
            ..VoiceOptions::default()
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    let _ = VOICE.set(voice);

    Ok(format!("in \"{}\"", channel.name))
}

/// `/frame/latest?seq=N`: the newest frame of the first remote video, as a 16 byte header
/// (width, height as u32, sequence as u64, little endian) and the packed I420 planes; an
/// empty 204 when there is no video yet or the page already has that frame.
/// `/frame/stats?...`: what the page displayed in the last second, printed here
fn serve(request: dioxus::desktop::AssetRequest) -> Response<Vec<u8>> {
    let empty = || Response::builder().status(204).body(Vec::new()).unwrap();
    let path = request.uri().path();
    let query = request.uri().query().unwrap_or_default();

    if path == "/frame/stats" {
        println!("display: {}", query.replace('&', ", ").replace('=', " "));
        return empty();
    }

    let Some(voice) = VOICE.get() else {
        return empty();
    };
    let Some(video) = voice
        .video()
        .into_iter()
        .max_by_key(|video| u64::from(video.width) * u64::from(video.height))
    else {
        return empty();
    };
    let Some(frame) = voice.latest_frame(video.user_id, video.kind) else {
        return empty();
    };
    let have: u64 = query
        .strip_prefix("seq=")
        .and_then(|seq| seq.parse().ok())
        .unwrap_or(0);

    if frame.sequence == have {
        return empty();
    }

    let mut body = Vec::with_capacity(16 + frame.data.len());

    body.extend_from_slice(&frame.width.to_le_bytes());
    body.extend_from_slice(&frame.height.to_le_bytes());
    body.extend_from_slice(&frame.sequence.to_le_bytes());
    body.extend_from_slice(&frame.data);

    Response::builder()
        .header("content-type", "application/octet-stream")
        .header("cache-control", "no-store")
        .body(body)
        .unwrap()
}

/// fetches the newest frame whenever the previous one is drawn, and draws it with WebGL:
/// three single channel textures (Y, U, V) and a BT.601 limited range conversion
const VIEWER: &str = r#"
const canvas = document.getElementById('video');
const label = document.getElementById('stats');
const gl = canvas.getContext('webgl', { antialias: false, alpha: false });
const shader = (type, source) => {
  const s = gl.createShader(type);
  gl.shaderSource(s, source);
  gl.compileShader(s);
  return s;
};
const program = gl.createProgram();
gl.attachShader(program, shader(gl.VERTEX_SHADER, `
  attribute vec2 p; varying vec2 uv;
  void main() { uv = vec2((p.x + 1.0) / 2.0, (1.0 - p.y) / 2.0); gl_Position = vec4(p, 0.0, 1.0); }`));
gl.attachShader(program, shader(gl.FRAGMENT_SHADER, `
  precision mediump float; varying vec2 uv; uniform sampler2D ty, tu, tv;
  void main() {
    float y = 1.1643 * (texture2D(ty, uv).r - 0.0625);
    float u = texture2D(tu, uv).r - 0.5, v = texture2D(tv, uv).r - 0.5;
    gl_FragColor = vec4(y + 1.5958 * v, y - 0.39173 * u - 0.8129 * v, y + 2.017 * u, 1.0);
  }`));
gl.linkProgram(program);
gl.useProgram(program);
gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
const p = gl.getAttribLocation(program, 'p');
gl.enableVertexAttribArray(p);
gl.vertexAttribPointer(p, 2, gl.FLOAT, false, 0, 0);
gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
const textures = ['ty', 'tu', 'tv'].map((name, unit) => {
  const t = gl.createTexture();
  gl.activeTexture(gl.TEXTURE0 + unit);
  gl.bindTexture(gl.TEXTURE_2D, t);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR],
      [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) {
    gl.texParameteri(gl.TEXTURE_2D, k, v);
  }
  gl.uniform1i(gl.getUniformLocation(program, name), unit);
  return t;
});

let seq = 0, shown = 0, polls = 0, fetchMs = 0, drawMs = 0, size = '';
const step = async () => {
  const started = performance.now();
  const response = await fetch(`/frame/latest?seq=${seq}`, { cache: 'no-store' });
  polls += 1;
  if (response.status === 200) {
    const buffer = await response.arrayBuffer();
    const fetched = performance.now();
    const view = new DataView(buffer);
    const w = view.getUint32(0, true), h = view.getUint32(4, true);
    const cw = (w + 1) >> 1, ch = (h + 1) >> 1;
    seq = Number(view.getBigUint64(8, true));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w; canvas.height = h; gl.viewport(0, 0, w, h);
    }
    const planes = [[w, h, 16], [cw, ch, 16 + w * h], [cw, ch, 16 + w * h + cw * ch]];
    planes.forEach(([pw, ph, offset], unit) => {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, textures[unit]);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, pw, ph, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE,
        new Uint8Array(buffer, offset, pw * ph));
    });
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    shown += 1;
    fetchMs += fetched - started;
    drawMs += performance.now() - fetched;
    size = `${w}x${h}`;
  }
  requestAnimationFrame(step);
};
requestAnimationFrame(step);

setInterval(() => {
  const text = `size=${size || 'none'}&shown_fps=${shown}&polls=${polls}` +
    `&fetch_ms=${shown ? (fetchMs / shown).toFixed(1) : 0}&draw_ms=${shown ? (drawMs / shown).toFixed(1) : 0}`;
  label.textContent = text.replaceAll('&', '  ');
  fetch(`/frame/stats?${text}`);
  shown = 0; polls = 0; fetchMs = 0; drawMs = 0;
}, 1000);
"#;

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut status = use_signal(|| "joining…".to_owned());

    use_asset_handler("frame", |request, responder| {
        responder.respond(serve(request));
    });

    use_future(move || async move {
        match join().await {
            Ok(text) => {
                status.set(text);
                let _ = document::eval(VIEWER).await;
            }
            Err(error) => status.set(format!("could not join: {error}")),
        }
    });

    rsx! {
        document::Title { "Video view" }
        style { "html, body {{ margin: 0; background: #111; color: #ddd; font: 13px system-ui; }} canvas {{ width: 100vw; display: block; }}" }
        p { "{status} " span { id: "stats" } }
        canvas { id: "video", width: "640", height: "360" }
    }
}
