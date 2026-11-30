//! Port of mediasoup-client 3.26 `ortc.js` and `handlers/ortc/utils.js`: validating RTP
//! capabilities and parameters, and matching local against remote capabilities.
//!
//! Works on the same loose JSON shapes as the JavaScript, including its quirks:
//! `rtcp.reducedSize` is always forced to `true`, and an RTCP feedback `parameter` that is
//! missing differs from an empty one until normalisation adds `""`.
//!
//! Strict H264 matching uses the port of h264-profile-level-id in [`crate::h264`]. Where
//! mediasoup-client matches with `modify: true` (building extended capabilities), the
//! chosen `profile-level-id` is written into both codecs in place, as in JavaScript: the
//! router's capabilities change for every later match, which the fixtures record.

use crate::{Error, Result, h264, js};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

type Object = Map<String, Value>;

static MIME_TYPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(audio|video)/(.+)").unwrap());
static RTX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i).+/rtx$").unwrap());

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn object_mut<'a>(value: &'a mut Value, what: &str) -> Result<&'a mut Object> {
    value
        .as_object_mut()
        .ok_or_else(|| invalid(format!("{what} is not an object")))
}

/// arrays that are optional: missing becomes `[]`, anything else that is not an array throws
fn ensure_array<'a>(object: &'a mut Object, key: &str, what: &str) -> Result<&'a mut Vec<Value>> {
    if js::truthy(object.get(key)) && !object[key].is_array() {
        return Err(invalid(format!("{what} is not an array")));
    }

    if !object.get(key).is_some_and(Value::is_array) {
        object.insert(key.into(), json!([]));
    }

    Ok(object
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .expect("just ensured"))
}

fn normalize_codec_parameters(object: &mut Object) -> Result<()> {
    if !object.get("parameters").is_some_and(Value::is_object) {
        object.insert("parameters".into(), json!({}));
    }

    let parameters = object["parameters"].as_object_mut().expect("just ensured");

    for (key, value) in parameters.iter_mut() {
        if value.is_null() {
            *value = json!("");
        }

        if !value.is_string() && !value.is_number() {
            return Err(invalid(format!(
                "invalid codec parameter [key:{key}s, value:{value}]"
            )));
        }

        if key == "apt" && !value.is_number() {
            return Err(invalid("invalid codec apt parameter"));
        }
    }

    if !object.get("rtcpFeedback").is_some_and(Value::is_array) {
        object.insert("rtcpFeedback".into(), json!([]));
    }

    for feedback in object["rtcpFeedback"].as_array_mut().expect("just ensured") {
        validate_and_normalize_rtcp_feedback(feedback)?;
    }

    Ok(())
}

/// `audio` or `video` from the mime type, which must look like `audio/opus`
fn mime_kind(object: &Object) -> Result<String> {
    let mime_type = object
        .get("mimeType")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("missing codec.mimeType"))?;

    let captures = MIME_TYPE
        .captures(mime_type)
        .ok_or_else(|| invalid("invalid codec.mimeType"))?;

    Ok(captures[1].to_lowercase())
}

fn normalize_channels(object: &mut Object, kind: &str) {
    if kind == "audio" {
        if !object.get("channels").is_some_and(Value::is_number) {
            object.insert("channels".into(), json!(1));
        }
    } else {
        object.remove("channels");
    }
}

fn validate_and_normalize_rtp_codec_capability(codec: &mut Value) -> Result<()> {
    let object = object_mut(codec, "codec")?;
    let kind = mime_kind(object)?;

    // kind is simply overridden with the media part of the mime type
    object.insert("kind".into(), json!(kind));

    if !object
        .get("preferredPayloadType")
        .is_some_and(Value::is_number)
    {
        return Err(invalid("missing codec.preferredPayloadType"));
    }
    if !object.get("clockRate").is_some_and(Value::is_number) {
        return Err(invalid("missing codec.clockRate"));
    }

    normalize_channels(object, &kind);
    normalize_codec_parameters(object)
}

fn validate_and_normalize_rtcp_feedback(feedback: &mut Value) -> Result<()> {
    let object = object_mut(feedback, "fb")?;

    if !object
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| !t.is_empty())
    {
        return Err(invalid("missing fb.type"));
    }

    if !object
        .get("parameter")
        .and_then(Value::as_str)
        .is_some_and(|p| !p.is_empty())
    {
        object.insert("parameter".into(), json!(""));
    }

    Ok(())
}

fn validate_and_normalize_rtp_header_extension(extension: &mut Value) -> Result<()> {
    let object = object_mut(extension, "ext")?;

    if !matches!(
        object.get("kind").and_then(Value::as_str),
        Some("audio" | "video")
    ) {
        return Err(invalid("invalid ext.kind"));
    }
    if !object
        .get("uri")
        .and_then(Value::as_str)
        .is_some_and(|u| !u.is_empty())
    {
        return Err(invalid("missing ext.uri"));
    }
    if !object.get("preferredId").is_some_and(Value::is_number) {
        return Err(invalid("missing ext.preferredId"));
    }

    let encrypt = object.get("preferredEncrypt");

    if js::truthy(encrypt) && !encrypt.is_some_and(Value::is_boolean) {
        return Err(invalid("invalid ext.preferredEncrypt"));
    } else if !js::truthy(encrypt) {
        object.insert("preferredEncrypt".into(), json!(false));
    }

    let direction = object.get("direction");

    if js::truthy(direction) && !direction.is_some_and(Value::is_string) {
        return Err(invalid("invalid ext.direction"));
    } else if !js::truthy(direction) {
        object.insert("direction".into(), json!("sendrecv"));
    }

    Ok(())
}

/// `ortc.validateAndNormalizeRtpCapabilities`
pub fn validate_and_normalize_rtp_capabilities(caps: &mut Value) -> Result<()> {
    let object = object_mut(caps, "caps")?;

    for codec in ensure_array(object, "codecs", "caps.codecs")? {
        validate_and_normalize_rtp_codec_capability(codec)?;
    }

    for extension in ensure_array(object, "headerExtensions", "caps.headerExtensions")? {
        validate_and_normalize_rtp_header_extension(extension)?;
    }

    Ok(())
}

fn validate_and_normalize_rtp_codec_parameters(codec: &mut Value) -> Result<()> {
    let object = object_mut(codec, "codec")?;
    let kind = mime_kind(object)?;

    if !object.get("payloadType").is_some_and(Value::is_number) {
        return Err(invalid("missing codec.payloadType"));
    }
    if !object.get("clockRate").is_some_and(Value::is_number) {
        return Err(invalid("missing codec.clockRate"));
    }

    normalize_channels(object, &kind);
    normalize_codec_parameters(object)
}

fn validate_rtp_header_extension_parameters(extension: &mut Value) -> Result<()> {
    let object = object_mut(extension, "ext")?;

    if !object
        .get("uri")
        .and_then(Value::as_str)
        .is_some_and(|u| !u.is_empty())
    {
        return Err(invalid("missing ext.uri"));
    }
    if !object.get("id").is_some_and(Value::is_number) {
        return Err(invalid("missing ext.id"));
    }

    let encrypt = object.get("encrypt");

    if js::truthy(encrypt) && !encrypt.is_some_and(Value::is_boolean) {
        return Err(invalid("invalid ext.encrypt"));
    } else if !js::truthy(encrypt) {
        object.insert("encrypt".into(), json!(false));
    }

    if !object.get("parameters").is_some_and(Value::is_object) {
        object.insert("parameters".into(), json!({}));
    }

    for value in object["parameters"]
        .as_object_mut()
        .expect("just ensured")
        .values_mut()
    {
        if value.is_null() {
            *value = json!("");
        }

        if !value.is_string() && !value.is_number() {
            return Err(invalid("invalid header extension parameter"));
        }
    }

    Ok(())
}

fn validate_and_normalize_rtp_encoding_parameters(encoding: &mut Value) -> Result<()> {
    let object = object_mut(encoding, "encoding")?;

    let check = |key: &str, ok: fn(&Value) -> bool, message: &str| -> Result<()> {
        let value = object.get(key);

        if js::truthy(value) && !value.is_some_and(ok) {
            return Err(invalid(message));
        }

        Ok(())
    };

    check("ssrc", Value::is_number, "invalid encoding.ssrc")?;
    check("rid", Value::is_string, "invalid encoding.rid")?;
    check("rtx", Value::is_object, "invalid encoding.rtx")?;

    if let Some(rtx) = object.get("rtx").filter(|rtx| js::truthy(Some(rtx)))
        && !rtx.get("ssrc").is_some_and(Value::is_number)
    {
        return Err(invalid("missing encoding.rtx.ssrc"));
    }

    check(
        "scalabilityMode",
        Value::is_string,
        "invalid encoding.scalabilityMode",
    )
}

fn validate_and_normalize_rtcp_parameters(rtcp: &mut Value) -> Result<()> {
    let object = object_mut(rtcp, "rtcp")?;
    let cname = object.get("cname");

    if js::truthy(cname) && !cname.is_some_and(Value::is_string) {
        return Err(invalid("invalid rtcp.cname"));
    }

    // as in the JavaScript: `!reducedSize || typeof reducedSize !== 'boolean'` sets it to
    // true, so it can never end up false
    object.insert("reducedSize".into(), json!(true));

    Ok(())
}

/// `ortc.validateAndNormalizeRtpParameters`
pub fn validate_and_normalize_rtp_parameters(params: &mut Value) -> Result<()> {
    let object = object_mut(params, "params")?;
    let mid = object.get("mid");

    if js::truthy(mid) && !mid.is_some_and(Value::is_string) {
        return Err(invalid("params.mid is not a string"));
    }

    let codecs = object
        .get_mut("codecs")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| invalid("missing params.codecs"))?;

    for codec in codecs {
        validate_and_normalize_rtp_codec_parameters(codec)?;
    }

    for extension in ensure_array(object, "headerExtensions", "params.headerExtensions")? {
        validate_rtp_header_extension_parameters(extension)?;
    }

    for encoding in ensure_array(object, "encodings", "params.encodings")? {
        validate_and_normalize_rtp_encoding_parameters(encoding)?;
    }

    if js::truthy(object.get("rtcp")) && !object["rtcp"].is_object() {
        return Err(invalid("params.rtcp is not an object"));
    } else if !js::truthy(object.get("rtcp")) {
        object.insert("rtcp".into(), json!({}));
    }

    validate_and_normalize_rtcp_parameters(object.get_mut("rtcp").expect("just ensured"))
}

fn is_rtx_codec(codec: Option<&Value>) -> bool {
    codec
        .and_then(|codec| codec.get("mimeType"))
        .and_then(Value::as_str)
        .is_some_and(|mime_type| RTX.is_match(mime_type))
}

fn lower_mime_type(codec: &Value) -> String {
    codec["mimeType"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase()
}

/// `codec.parameters[key] ?? 0`
fn parameter_or_zero(codec: &Value, key: &str) -> Value {
    match codec.get("parameters").and_then(|p| p.get(key)) {
        None | Some(Value::Null) => json!(0),
        Some(value) => value.clone(),
    }
}

/// what `matchCodecs` with `modify` does to both codecs' `profile-level-id` on a match
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProfileLevelChange {
    /// not a strict H264 match: nothing changes
    Keep,
    Set(String),
    Delete,
}

/// `matchCodecs`: `None` when the codecs do not match
fn codec_match(a: &Value, b: &Value, strict: bool) -> Option<ProfileLevelChange> {
    let a_mime = lower_mime_type(a);

    if a_mime != lower_mime_type(b) {
        return None;
    }

    if !js::strict_equal(js::get(a, "clockRate"), js::get(b, "clockRate"))
        || !js::strict_equal(js::get(a, "channels"), js::get(b, "channels"))
    {
        return None;
    }

    let params = |codec: &Value| codec.get("parameters").cloned().unwrap_or(json!({}));

    match a_mime.as_str() {
        "video/h264" if strict => {
            let (a_params, b_params) = (params(a), params(b));

            if !js::strict_equal(
                Some(&parameter_or_zero(a, "packetization-mode")),
                Some(&parameter_or_zero(b, "packetization-mode")),
            ) || !h264::is_same_profile(&a_params, &b_params)
            {
                return None;
            }

            match h264::generate_profile_level_id_string_for_answer(&a_params, &b_params) {
                Err(_) => None,
                Ok(Some(selected)) => Some(ProfileLevelChange::Set(selected)),
                Ok(None) => Some(ProfileLevelChange::Delete),
            }
        }
        "video/vp9" if strict => js::strict_equal(
            Some(&parameter_or_zero(a, "profile-id")),
            Some(&parameter_or_zero(b, "profile-id")),
        )
        .then_some(ProfileLevelChange::Keep),
        _ => Some(ProfileLevelChange::Keep),
    }
}

fn match_codecs(a: &Value, b: &Value, strict: bool) -> bool {
    codec_match(a, b, strict).is_some()
}

/// the `modify` part of `matchCodecs`, applied to one codec
fn apply_profile_level_change(codec: &mut Value, change: &ProfileLevelChange) {
    let Some(parameters) = codec.get_mut("parameters").and_then(Value::as_object_mut) else {
        return;
    };

    match change {
        ProfileLevelChange::Keep => {}
        ProfileLevelChange::Set(selected) => {
            parameters.insert("profile-level-id".into(), json!(selected));
        }
        ProfileLevelChange::Delete => {
            parameters.remove("profile-level-id");
        }
    }
}

/// the first codec in `candidates` matching `codec` strictly (`candidate` first, as the
/// JavaScript calls it), with both changed as `modify` does; its index
fn find_match_and_modify(candidates: &mut Value, codec: &mut Value) -> Option<usize> {
    let list = candidates.get_mut("codecs").and_then(Value::as_array_mut)?;

    list.iter_mut().enumerate().find_map(|(index, candidate)| {
        let change = codec_match(candidate, codec, true)?;

        apply_profile_level_change(candidate, &change);
        apply_profile_level_change(codec, &change);

        Some(index)
    })
}

fn match_header_extensions(a: &Value, b: &Value) -> bool {
    let a_kind = a.get("kind").filter(|kind| js::truthy(Some(kind)));
    let b_kind = b.get("kind").filter(|kind| js::truthy(Some(kind)));

    if let (Some(a_kind), Some(b_kind)) = (a_kind, b_kind)
        && a_kind != b_kind
    {
        return false;
    }

    a.get("uri") == b.get("uri")
}

/// keeps `b`'s entry for every feedback type `a` and `b` share
fn reduce_rtcp_feedback(a: &Value, b: &Value) -> Vec<Value> {
    let empty = Vec::new();
    let a_list = a
        .get("rtcpFeedback")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let b_list = b
        .get("rtcpFeedback")
        .and_then(Value::as_array)
        .unwrap_or(&empty);

    a_list
        .iter()
        .filter_map(|a_fb| {
            b_list
                .iter()
                .find(|b_fb| {
                    let same_type = b_fb.get("type") == a_fb.get("type");
                    let a_parameter = a_fb.get("parameter");
                    let b_parameter = b_fb.get("parameter");
                    let same_parameter = js::strict_equal(b_parameter, a_parameter)
                        || (!js::truthy(b_parameter) && !js::truthy(a_parameter));

                    same_type && same_parameter
                })
                .cloned()
        })
        .collect()
}

fn codecs_of(caps: &Value) -> &[Value] {
    caps.get("codecs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn extended_codec(local: &Value, remote: &Value) -> Value {
    let mut codec = Object::new();

    js::set_defined(&mut codec, "kind", local.get("kind"));
    js::set_defined(&mut codec, "mimeType", local.get("mimeType"));
    js::set_defined(&mut codec, "clockRate", local.get("clockRate"));
    js::set_defined(&mut codec, "channels", local.get("channels"));
    js::set_defined(
        &mut codec,
        "localPayloadType",
        local.get("preferredPayloadType"),
    );
    js::set_defined(
        &mut codec,
        "remotePayloadType",
        remote.get("preferredPayloadType"),
    );
    codec.insert(
        "localParameters".into(),
        js::get_or(local, "parameters", json!({})),
    );
    codec.insert(
        "remoteParameters".into(),
        js::get_or(remote, "parameters", json!({})),
    );
    codec.insert(
        "rtcpFeedback".into(),
        Value::Array(reduce_rtcp_feedback(local, remote)),
    );

    Value::Object(codec)
}

/// `ortc.getExtendedRtpCapabilities`. Like the JavaScript it changes the matched H264
/// codecs of both `local_caps` and `remote_caps` in place (see the module notes)
pub fn get_extended_rtp_capabilities(
    local_caps: &mut Value,
    remote_caps: &mut Value,
    prefer_local_codecs_order: bool,
) -> Value {
    let mut codecs = Vec::new();

    if prefer_local_codecs_order {
        for index in 0..codecs_of(local_caps).len() {
            if is_rtx_codec(codecs_of(local_caps).get(index)) {
                continue;
            }

            let mut local = codecs_of(local_caps)[index].clone();

            if let Some(found) = find_match_and_modify(remote_caps, &mut local) {
                local_caps["codecs"][index] = local.clone();
                codecs.push(extended_codec(&local, &codecs_of(remote_caps)[found]));
            }
        }
    } else {
        for index in 0..codecs_of(remote_caps).len() {
            if is_rtx_codec(codecs_of(remote_caps).get(index)) {
                continue;
            }

            let mut remote = codecs_of(remote_caps)[index].clone();

            if let Some(found) = find_match_and_modify(local_caps, &mut remote) {
                remote_caps["codecs"][index] = remote.clone();
                codecs.push(extended_codec(&codecs_of(local_caps)[found], &remote));
            }
        }
    }

    for codec in &mut codecs {
        let local_rtx = codecs_of(local_caps).iter().find(|local| {
            is_rtx_codec(Some(local))
                && js::strict_equal(
                    local["parameters"].get("apt"),
                    codec.get("localPayloadType"),
                )
        });
        let remote_rtx = codecs_of(remote_caps).iter().find(|remote| {
            is_rtx_codec(Some(remote))
                && js::strict_equal(
                    remote["parameters"].get("apt"),
                    codec.get("remotePayloadType"),
                )
        });

        if let (Some(local_rtx), Some(remote_rtx)) = (local_rtx, remote_rtx) {
            let object = codec.as_object_mut().expect("object");

            js::set_defined(
                object,
                "localRtxPayloadType",
                local_rtx.get("preferredPayloadType"),
            );
            js::set_defined(
                object,
                "remoteRtxPayloadType",
                remote_rtx.get("preferredPayloadType"),
            );
        }
    }

    let mut header_extensions = Vec::new();
    let empty = Vec::new();
    let local_extensions = local_caps["headerExtensions"].as_array().unwrap_or(&empty);

    for remote in remote_caps["headerExtensions"].as_array().unwrap_or(&empty) {
        let Some(local) = local_extensions
            .iter()
            .find(|local| match_header_extensions(local, remote))
        else {
            continue;
        };

        let direction = match remote.get("direction").and_then(Value::as_str) {
            Some("recvonly") => "sendonly",
            Some("sendonly") => "recvonly",
            Some("inactive") => "inactive",
            _ => "sendrecv",
        };

        let mut extension = Object::new();

        js::set_defined(&mut extension, "kind", remote.get("kind"));
        js::set_defined(&mut extension, "uri", remote.get("uri"));
        js::set_defined(&mut extension, "sendId", local.get("preferredId"));
        js::set_defined(&mut extension, "recvId", remote.get("preferredId"));
        extension.insert(
            "encrypt".into(),
            js::get_or(local, "preferredEncrypt", json!(false)),
        );
        extension.insert("direction".into(), json!(direction));

        header_extensions.push(Value::Object(extension));
    }

    json!({ "codecs": codecs, "headerExtensions": header_extensions })
}

fn get_rtp_capabilities(extended: &Value, sending: bool) -> Value {
    let direction = if sending { "sendonly" } else { "recvonly" };
    let payload_key = if sending {
        "localPayloadType"
    } else {
        "remotePayloadType"
    };
    let mut codecs = Vec::new();

    for extended_codec in codecs_of(extended) {
        let mut codec = Object::new();

        js::set_defined(&mut codec, "kind", extended_codec.get("kind"));
        js::set_defined(&mut codec, "mimeType", extended_codec.get("mimeType"));
        js::set_defined(
            &mut codec,
            "preferredPayloadType",
            extended_codec.get(payload_key),
        );
        js::set_defined(&mut codec, "clockRate", extended_codec.get("clockRate"));
        js::set_defined(&mut codec, "channels", extended_codec.get("channels"));
        js::set_defined(
            &mut codec,
            "parameters",
            extended_codec.get("localParameters"),
        );
        js::set_defined(
            &mut codec,
            "rtcpFeedback",
            extended_codec.get("rtcpFeedback"),
        );
        codecs.push(Value::Object(codec));

        let local_rtx = extended_codec.get("localRtxPayloadType");
        let remote_rtx = extended_codec.get("remoteRtxPayloadType");

        if !js::truthy(local_rtx) || !js::truthy(remote_rtx) {
            continue;
        }

        let rtx_key = if sending {
            "localRtxPayloadType"
        } else {
            "remoteRtxPayloadType"
        };
        let kind = extended_codec["kind"].as_str().unwrap_or_default();
        let mut rtx = Object::new();

        js::set_defined(&mut rtx, "kind", extended_codec.get("kind"));
        rtx.insert("mimeType".into(), json!(format!("{kind}/rtx")));
        js::set_defined(
            &mut rtx,
            "preferredPayloadType",
            extended_codec.get(rtx_key),
        );
        js::set_defined(&mut rtx, "clockRate", extended_codec.get("clockRate"));
        rtx.insert(
            "parameters".into(),
            json!({ "apt": extended_codec.get(payload_key) }),
        );
        rtx.insert("rtcpFeedback".into(), json!([]));
        codecs.push(Value::Object(rtx));
    }

    let mut header_extensions = Vec::new();
    let empty = Vec::new();

    for extended_extension in extended["headerExtensions"].as_array().unwrap_or(&empty) {
        let extension_direction = extended_extension.get("direction").and_then(Value::as_str);

        if extension_direction != Some("sendrecv") && extension_direction != Some(direction) {
            continue;
        }

        let mut extension = Object::new();

        js::set_defined(&mut extension, "kind", extended_extension.get("kind"));
        js::set_defined(&mut extension, "uri", extended_extension.get("uri"));
        js::set_defined(
            &mut extension,
            "preferredId",
            extended_extension.get(if sending { "sendId" } else { "recvId" }),
        );
        extension.insert(
            "preferredEncrypt".into(),
            js::get_or(extended_extension, "encrypt", json!(false)),
        );
        js::set_defined(
            &mut extension,
            "direction",
            extended_extension.get("direction"),
        );
        header_extensions.push(Value::Object(extension));
    }

    json!({ "codecs": codecs, "headerExtensions": header_extensions })
}

/// `ortc.getRecvRtpCapabilities`
pub fn get_recv_rtp_capabilities(extended: &Value) -> Value {
    get_rtp_capabilities(extended, false)
}

/// `ortc.getSendRtpCapabilities`
pub fn get_send_rtp_capabilities(extended: &Value) -> Value {
    get_rtp_capabilities(extended, true)
}

const TRANSPORT_CC: &str =
    "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";
const ABS_SEND_TIME: &str = "http://www.webrtc.org/experiments/rtp-hdrext/abs-send-time";

fn sending_parameters(kind: &str, extended: &Value, parameters_key: &str) -> Value {
    let mut codecs = Vec::new();

    for extended_codec in codecs_of(extended) {
        if extended_codec.get("kind").and_then(Value::as_str) != Some(kind) {
            continue;
        }

        let mut codec = Object::new();

        js::set_defined(&mut codec, "mimeType", extended_codec.get("mimeType"));
        js::set_defined(
            &mut codec,
            "payloadType",
            extended_codec.get("localPayloadType"),
        );
        js::set_defined(&mut codec, "clockRate", extended_codec.get("clockRate"));
        js::set_defined(&mut codec, "channels", extended_codec.get("channels"));
        js::set_defined(&mut codec, "parameters", extended_codec.get(parameters_key));
        js::set_defined(
            &mut codec,
            "rtcpFeedback",
            extended_codec.get("rtcpFeedback"),
        );
        codecs.push(Value::Object(codec));

        if js::truthy(extended_codec.get("localRtxPayloadType")) {
            let mut rtx = Object::new();

            rtx.insert("mimeType".into(), json!(format!("{kind}/rtx")));
            js::set_defined(
                &mut rtx,
                "payloadType",
                extended_codec.get("localRtxPayloadType"),
            );
            js::set_defined(&mut rtx, "clockRate", extended_codec.get("clockRate"));
            rtx.insert(
                "parameters".into(),
                json!({ "apt": extended_codec.get("localPayloadType") }),
            );
            rtx.insert("rtcpFeedback".into(), json!([]));
            codecs.push(Value::Object(rtx));
        }
    }

    let mut header_extensions = Vec::new();
    let empty = Vec::new();

    for extended_extension in extended["headerExtensions"].as_array().unwrap_or(&empty) {
        let extension_kind = extended_extension.get("kind");
        let direction = extended_extension.get("direction").and_then(Value::as_str);

        if (js::truthy(extension_kind) && extension_kind.and_then(Value::as_str) != Some(kind))
            || (direction != Some("sendrecv") && direction != Some("sendonly"))
        {
            continue;
        }

        let mut extension = Object::new();

        js::set_defined(&mut extension, "uri", extended_extension.get("uri"));
        js::set_defined(&mut extension, "id", extended_extension.get("sendId"));
        js::set_defined(&mut extension, "encrypt", extended_extension.get("encrypt"));
        extension.insert("parameters".into(), json!({}));
        header_extensions.push(Value::Object(extension));
    }

    json!({
        "codecs": codecs,
        "headerExtensions": header_extensions,
        "encodings": [],
        "rtcp": {},
    })
}

/// `ortc.getSendingRtpParameters`: mid, encodings and rtcp are left for the caller
pub fn get_sending_rtp_parameters(kind: &str, extended: &Value) -> Value {
    sending_parameters(kind, extended, "localParameters")
}

/// `ortc.getSendingRemoteRtpParameters`, suitable for the remote SDP answer
pub fn get_sending_remote_rtp_parameters(kind: &str, extended: &Value) -> Value {
    let mut parameters = sending_parameters(kind, extended, "remoteParameters");
    let uses = |uri: &str| {
        parameters["headerExtensions"]
            .as_array()
            .is_some_and(|list| {
                list.iter()
                    .any(|ext| ext.get("uri").and_then(Value::as_str) == Some(uri))
            })
    };

    // transport-cc when available, REMB otherwise, neither without a matching extension
    let removed: &[&str] = if uses(TRANSPORT_CC) {
        &["goog-remb"]
    } else if uses(ABS_SEND_TIME) {
        &["transport-cc"]
    } else {
        &["transport-cc", "goog-remb"]
    };

    for codec in parameters["codecs"].as_array_mut().expect("codecs") {
        let feedback = js::get_or(codec, "rtcpFeedback", json!([]));
        let kept: Vec<Value> = feedback
            .as_array()
            .map(|list| {
                list.iter()
                    .filter(|fb| {
                        !removed
                            .contains(&fb.get("type").and_then(Value::as_str).unwrap_or_default())
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        codec["rtcpFeedback"] = Value::Array(kept);
    }

    parameters
}

/// `ortc.reduceCodecs`: the first codec (or the first match for `capability_codec`) and its
/// RTX codec if it follows it
pub fn reduce_codecs(codecs: &[Value], capability_codec: Option<&Value>) -> Result<Vec<Value>> {
    let mut filtered = Vec::new();

    match capability_codec {
        None => {
            if let Some(first) = codecs.first() {
                filtered.push(first.clone());
            }

            if is_rtx_codec(codecs.get(1)) {
                filtered.push(codecs[1].clone());
            }
        }
        Some(capability) => {
            for (index, codec) in codecs.iter().enumerate() {
                if match_codecs(codec, capability, true) {
                    filtered.push(codec.clone());

                    if is_rtx_codec(codecs.get(index + 1)) {
                        filtered.push(codecs[index + 1].clone());
                    }

                    break;
                }
            }

            if filtered.is_empty() {
                return Err(invalid("no matching codec found"));
            }
        }
    }

    Ok(filtered)
}

/// `ortc.canSend`
pub fn can_send(kind: &str, rtp_capabilities: &Value) -> bool {
    codecs_of(rtp_capabilities)
        .iter()
        .any(|codec| codec.get("kind").and_then(Value::as_str) == Some(kind))
}

/// `ortc.canReceive`; like the JavaScript it normalises `rtp_parameters` in place
pub fn can_receive(rtp_parameters: &mut Value, rtp_capabilities: &Value) -> Result<bool> {
    validate_and_normalize_rtp_parameters(rtp_parameters)?;

    let Some(first) = rtp_parameters["codecs"]
        .as_array()
        .and_then(|codecs| codecs.first())
    else {
        return Ok(false);
    };

    Ok(codecs_of(rtp_capabilities)
        .iter()
        .any(|codec| js::strict_equal(codec.get("preferredPayloadType"), first.get("payloadType"))))
}

/// `ortcUtils.addNackSupportForOpus`: libwebrtc supports NACK for Opus but does not
/// announce it
pub fn add_nack_support_for_opus(rtp_capabilities: &mut Value) {
    let Some(codecs) = rtp_capabilities
        .get_mut("codecs")
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    for codec in codecs {
        let mime_type = lower_mime_type(codec);

        if mime_type != "audio/opus" && mime_type != "audio/multiopus" {
            continue;
        }

        let has_nack = codec
            .get("rtcpFeedback")
            .and_then(Value::as_array)
            .is_some_and(|list| {
                list.iter().any(|fb| {
                    fb.get("type").and_then(Value::as_str) == Some("nack")
                        && !js::truthy(fb.get("parameter"))
                })
            });

        if has_nack {
            continue;
        }

        let object = codec.as_object_mut().expect("codec object");

        if !object.get("rtcpFeedback").is_some_and(Value::is_array) {
            object.insert("rtcpFeedback".into(), json!([]));
        }

        object["rtcpFeedback"]
            .as_array_mut()
            .expect("just ensured")
            .push(json!({ "type": "nack" }));
    }
}

/// `ortcUtils.getMsidStreamIdAndTrackId`
pub fn get_msid_stream_id_and_track_id(msid: Option<&Value>) -> (Option<String>, Option<String>) {
    let Some(msid) = msid.and_then(Value::as_str) else {
        return (None, None);
    };

    let mut parts = msid.split_whitespace();

    match parts.next() {
        Some(stream_id) => (Some(stream_id.to_owned()), parts.next().map(str::to_owned)),
        None => (None, None),
    }
}
