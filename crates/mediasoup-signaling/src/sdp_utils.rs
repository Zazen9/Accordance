//! Port of mediasoup-client 3.26 `handlers/sdp/commonUtils.js` and the encoding part of
//! `handlers/sdp/unifiedPlanUtils.js`. All of these read or edit parsed SDP objects.

use crate::{Error, Result, js, sdp};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

type Object = Map<String, Value>;

static RTX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i).+/rtx$").unwrap());

fn media_list(sdp_object: &Value) -> &[Value] {
    sdp_object
        .get("media")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn list<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// `commonUtils.extractRtpCapabilities`. BUNDLE is assumed, so every m= section shares
/// payload types and extension ids; extensions are keyed by kind and id so an id shared by
/// audio and video keeps one entry per kind
pub fn extract_rtp_capabilities(sdp_object: &Value) -> Value {
    // insertion ordered maps, as JavaScript `Map`s are: replacing keeps the position
    let mut codecs: Vec<(Value, Value)> = Vec::new();
    let mut header_extensions: Vec<(String, Value)> = Vec::new();

    for m in media_list(sdp_object) {
        let kind = match m.get("type").and_then(Value::as_str) {
            Some(kind @ ("audio" | "video")) => kind,
            _ => continue,
        };

        for rtp in list(m, "rtp") {
            let mut codec = Object::new();

            codec.insert("kind".into(), json!(kind));
            codec.insert(
                "mimeType".into(),
                json!(format!("{kind}/{}", sdp::js_string(rtp.get("codec")))),
            );
            js::set_defined(&mut codec, "preferredPayloadType", rtp.get("payload"));
            js::set_defined(&mut codec, "clockRate", rtp.get("rate"));
            js::set_defined(&mut codec, "channels", rtp.get("encoding"));
            codec.insert("parameters".into(), json!({}));
            codec.insert("rtcpFeedback".into(), json!([]));

            let payload = rtp.get("payload").cloned().unwrap_or(Value::Null);
            let codec = Value::Object(codec);

            match codecs
                .iter_mut()
                .find(|(key, _)| js::strict_equal(Some(key), Some(&payload)))
            {
                Some(entry) => entry.1 = codec,
                None => codecs.push((payload, codec)),
            }
        }

        for fmtp in list(m, "fmtp") {
            let config = sdp::js_string(fmtp.get("config"));
            let mut parameters = sdp::parse_params(&config);

            if let Some(value) = parameters.get("profile-level-id").cloned() {
                parameters.insert(
                    "profile-level-id".into(),
                    json!(sdp::js_string(Some(&value))),
                );
            }

            if let Some((_, codec)) = codecs
                .iter_mut()
                .find(|(key, _)| js::strict_equal(Some(key), fmtp.get("payload")))
            {
                codec["parameters"] = Value::Object(parameters);
            }
        }

        for fb in list(m, "rtcpFb") {
            let mut feedback = Object::new();

            js::set_defined(&mut feedback, "type", fb.get("type"));

            if js::truthy(fb.get("subtype")) {
                js::set_defined(&mut feedback, "parameter", fb.get("subtype"));
            }

            let feedback = Value::Object(feedback);

            if fb.get("payload").and_then(Value::as_str) != Some("*") {
                let payload = sdp::to_int_if_int(&sdp::js_string(fb.get("payload")));
                // `Number(fb.payload)`
                let payload = match payload {
                    Value::String(text) => sdp::number_value(text.parse().unwrap_or(f64::NAN)),
                    other => other,
                };

                if let Some((_, codec)) = codecs
                    .iter_mut()
                    .find(|(key, _)| js::strict_equal(Some(key), Some(&payload)))
                {
                    codec["rtcpFeedback"]
                        .as_array_mut()
                        .expect("array")
                        .push(feedback);
                }
            } else {
                for (_, codec) in &mut codecs {
                    let same_kind = codec["kind"].as_str() == Some(kind);
                    let is_rtx = RTX.is_match(codec["mimeType"].as_str().unwrap_or_default());

                    if same_kind && !is_rtx {
                        codec["rtcpFeedback"]
                            .as_array_mut()
                            .expect("array")
                            .push(feedback.clone());
                    }
                }
            }
        }

        for ext in list(m, "ext") {
            // encrypted extensions are not supported by mediasoup
            if js::truthy(ext.get("encrypt-uri")) {
                continue;
            }

            let mut extension = Object::new();

            extension.insert("kind".into(), json!(kind));
            js::set_defined(&mut extension, "uri", ext.get("uri"));
            js::set_defined(&mut extension, "preferredId", ext.get("value"));

            let key = format!("{kind}:{}", sdp::js_string(ext.get("value")));
            let extension = Value::Object(extension);

            match header_extensions
                .iter_mut()
                .find(|(existing, _)| *existing == key)
            {
                Some(entry) => entry.1 = extension,
                None => header_extensions.push((key, extension)),
            }
        }
    }

    json!({
        "codecs": codecs.into_iter().map(|(_, codec)| codec).collect::<Vec<_>>(),
        "headerExtensions": header_extensions.into_iter().map(|(_, ext)| ext).collect::<Vec<_>>(),
    })
}

/// `commonUtils.extractDtlsParameters`
pub fn extract_dtls_parameters(sdp_object: &Value) -> Result<Value> {
    let mut setup = sdp_object.get("setup").cloned();
    let mut fingerprint = sdp_object.get("fingerprint").cloned();

    if !js::truthy(setup.as_ref()) || !js::truthy(fingerprint.as_ref()) {
        let open_media = media_list(sdp_object)
            .iter()
            .find(|m| !js::strict_equal(m.get("port"), Some(&json!(0))));

        if let Some(media) = open_media {
            if setup.is_none() || setup.as_ref().is_some_and(Value::is_null) {
                setup = media.get("setup").cloned();
            }
            if fingerprint.is_none() || fingerprint.as_ref().is_some_and(Value::is_null) {
                fingerprint = media.get("fingerprint").cloned();
            }
        }
    }

    let setup = setup
        .filter(|value| js::truthy(Some(value)))
        .ok_or_else(|| Error::Sdp("no a=setup found at SDP session or media level".into()))?;
    let fingerprint = fingerprint
        .filter(|value| js::truthy(Some(value)))
        .ok_or_else(|| Error::Sdp("no a=fingerprint found at SDP session or media level".into()))?;

    let mut dtls = Object::new();

    match setup.as_str() {
        Some("active") => dtls.insert("role".into(), json!("client")),
        Some("passive") => dtls.insert("role".into(), json!("server")),
        Some("actpass") => dtls.insert("role".into(), json!("auto")),
        _ => None,
    };

    let mut entry = Object::new();

    js::set_defined(&mut entry, "algorithm", fingerprint.get("type"));
    js::set_defined(&mut entry, "value", fingerprint.get("hash"));
    dtls.insert("fingerprints".into(), json!([entry]));

    Ok(Value::Object(dtls))
}

/// `commonUtils.getCname`
pub fn get_cname(offer_media_object: &Value) -> String {
    list(offer_media_object, "ssrcs")
        .iter()
        .find(|line| line.get("attribute").and_then(Value::as_str) == Some("cname"))
        .and_then(|line| line.get("value"))
        .map(|value| sdp::js_string(Some(value)))
        .unwrap_or_default()
}

/// `commonUtils.applyCodecParameters`: carries Opus `sprop-stereo` from the offer into the
/// answer as `stereo`
pub fn apply_codec_parameters(offer_rtp_parameters: &Value, answer_media_object: &mut Value) {
    for codec in list(offer_rtp_parameters, "codecs") {
        let mime_type = codec["mimeType"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();

        if mime_type != "audio/opus" {
            continue;
        }

        let payload_type = codec.get("payloadType");
        let has_rtp = list(answer_media_object, "rtp")
            .iter()
            .any(|rtp| js::strict_equal(rtp.get("payload"), payload_type));

        if !has_rtp {
            continue;
        }

        let object = answer_media_object.as_object_mut().expect("media object");

        if !object.get("fmtp").is_some_and(Value::is_array) {
            object.insert("fmtp".into(), json!([]));
        }

        let fmtps = object["fmtp"].as_array_mut().expect("just ensured");
        let index = match fmtps
            .iter()
            .position(|fmtp| js::strict_equal(fmtp.get("payload"), payload_type))
        {
            Some(index) => index,
            None => {
                fmtps.push(json!({ "payload": payload_type, "config": "" }));
                fmtps.len() - 1
            }
        };

        let mut parameters = sdp::parse_params(&sdp::js_string(fmtps[index].get("config")));

        if let Some(sprop_stereo) = codec.get("parameters").and_then(|p| p.get("sprop-stereo")) {
            let stereo = sdp::js_string(Some(sprop_stereo))
                .parse::<f64>()
                .unwrap_or(0.0)
                != 0.0;

            parameters.insert("stereo".into(), json!(if stereo { 1 } else { 0 }));
        }

        let config = parameters
            .iter()
            .map(|(key, value)| format!("{key}={}", sdp::js_string(Some(value))))
            .collect::<Vec<_>>()
            .join(";");

        fmtps[index]["config"] = json!(config);
    }
}

/// `unifiedPlanUtils.getRtpEncodings`: one encoding per media SSRC, with its RTX SSRC when
/// there is more than one codec
pub fn get_rtp_encodings(offer_media_object: &Value, codecs: &[Value]) -> Result<Vec<Value>> {
    let mut ssrcs: Vec<f64> = Vec::new();

    for line in list(offer_media_object, "ssrcs") {
        if js::truthy(line.get("id")) {
            let ssrc = line["id"].as_f64().unwrap_or(f64::NAN);

            if !ssrcs.contains(&ssrc) {
                ssrcs.push(ssrc);
            }
        }
    }

    if ssrcs.is_empty() {
        return Err(Error::Sdp("no a=ssrc lines found".into()));
    }

    let mut ssrc_to_rtx: Vec<(f64, Option<f64>)> = Vec::new();

    for line in list(offer_media_object, "ssrcGroups") {
        if line.get("semantics").and_then(Value::as_str) != Some("FID") {
            continue;
        }

        let text = sdp::js_string(line.get("ssrcs"));
        let mut parts = text
            .split_whitespace()
            .map(|part| part.parse::<f64>().unwrap_or(f64::NAN));
        let ssrc = parts.next().unwrap_or(f64::NAN);
        let rtx = parts.next().unwrap_or(f64::NAN);

        if ssrcs.contains(&ssrc) {
            ssrcs.retain(|s| *s != ssrc && *s != rtx);
            ssrc_to_rtx.push((ssrc, Some(rtx)));
        }
    }

    for ssrc in ssrcs {
        ssrc_to_rtx.push((ssrc, None));
    }

    Ok(ssrc_to_rtx
        .into_iter()
        .map(|(ssrc, rtx)| {
            let mut encoding = json!({ "ssrc": sdp::number_value(ssrc) });

            if let Some(rtx) = rtx.filter(|rtx| *rtx != 0.0 && !rtx.is_nan())
                && codecs.len() > 1
            {
                encoding["rtx"] = json!({ "ssrc": sdp::number_value(rtx) });
            }

            encoding
        })
        .collect())
}
