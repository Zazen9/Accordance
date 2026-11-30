//! Port of sdp-transform 3.0.0: SDP text to a JSON object and back.
//!
//! The object model is the same as the JavaScript library's (`serde_json::Value`, with key
//! order preserved), so mediasoup-client's logic ports line for line and parsed results
//! can be compared with fixtures captured from the real libraries.
//!
//! JavaScript specifics kept on purpose:
//! - `toIntIfInt`: a value becomes a number only when JavaScript would print that number
//!   back as exactly the same text, so `"007"` and huge session ids stay strings
//! - the writer's `%s`/`%d` formatting of missing (`undefined`) values
//!
//! Differences: the regexes are Rust `regex` syntax, so `[\w-_]` became `[\w_-]`, and `\w`
//! and `\s` are Unicode aware (SDP is ASCII in practice).

use regex::Regex;
use serde_json::{Map, Number, Value};
use std::sync::LazyLock;

type Object = Map<String, Value>;

#[derive(Clone, Copy)]
enum Target {
    /// stored under a key on the session or media object
    Name(&'static str),
    /// appended to an array under a key
    Push(&'static str),
    /// the `m=` line, whose fields go straight onto the media object
    Root,
}

#[derive(Clone, Copy)]
enum Format {
    Text(&'static str),
    Dynamic(fn(&Object) -> String),
}

struct Rule {
    target: Target,
    reg: Regex,
    names: &'static [&'static str],
    format: Format,
}

impl Rule {
    fn new(
        target: Target,
        reg: Option<&str>,
        names: &'static [&'static str],
        format: Option<Format>,
    ) -> Self {
        Self {
            target,
            reg: Regex::new(reg.unwrap_or("(.*)")).expect("valid sdp grammar regex"),
            names,
            format: format.unwrap_or(Format::Text("%s")),
        }
    }
}

fn present(object: &Object, key: &str) -> bool {
    object.get(key).is_some_and(|value| !value.is_null())
}

/// JavaScript truthiness of a property
fn truthy(object: &Object, key: &str) -> bool {
    match object.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

static GRAMMAR: LazyLock<Vec<(char, Vec<Rule>)>> = LazyLock::new(|| {
    use Format::{Dynamic, Text};
    use Target::{Name, Push, Root};

    let rule = Rule::new;

    vec![
        (
            'v',
            vec![rule(Name("version"), Some(r"^(\d*)$"), &[], None)],
        ),
        (
            'o',
            vec![rule(
                Name("origin"),
                Some(r"^(\S*) (\d*) (\d*) (\S*) IP(\d) (\S*)"),
                &[
                    "username",
                    "sessionId",
                    "sessionVersion",
                    "netType",
                    "ipVer",
                    "address",
                ],
                Some(Text("%s %s %d %s IP%d %s")),
            )],
        ),
        ('s', vec![rule(Name("name"), None, &[], None)]),
        ('i', vec![rule(Name("description"), None, &[], None)]),
        ('u', vec![rule(Name("uri"), None, &[], None)]),
        ('e', vec![rule(Name("email"), None, &[], None)]),
        ('p', vec![rule(Name("phone"), None, &[], None)]),
        ('z', vec![rule(Name("timezones"), None, &[], None)]),
        ('r', vec![rule(Name("repeats"), None, &[], None)]),
        (
            't',
            vec![rule(
                Name("timing"),
                Some(r"^(\d*) (\d*)"),
                &["start", "stop"],
                Some(Text("%d %d")),
            )],
        ),
        (
            'c',
            vec![rule(
                Name("connection"),
                Some(r"^IN IP(\d) (\S*)"),
                &["version", "ip"],
                Some(Text("IN IP%d %s")),
            )],
        ),
        (
            'b',
            vec![rule(
                Push("bandwidth"),
                Some(r"^(TIAS|AS|CT|RR|RS):(\d*)"),
                &["type", "limit"],
                Some(Text("%s:%s")),
            )],
        ),
        (
            'm',
            vec![rule(
                Root,
                Some(r"^(\w*) (\d*) ([\w/]*)(?: (.*))?"),
                &["type", "port", "protocol", "payloads"],
                Some(Text("%s %d %s %s")),
            )],
        ),
        (
            'a',
            vec![
                rule(
                    Push("rtp"),
                    Some(r"^rtpmap:(\d*) ([\w\-.]*)(?:\s*/(\d*)(?:\s*/(\S*))?)?"),
                    &["payload", "codec", "rate", "encoding"],
                    Some(Dynamic(|o| {
                        if truthy(o, "encoding") {
                            "rtpmap:%d %s/%s/%s".into()
                        } else if truthy(o, "rate") {
                            "rtpmap:%d %s/%s".into()
                        } else {
                            "rtpmap:%d %s".into()
                        }
                    })),
                ),
                rule(
                    Push("fmtp"),
                    Some(r"^fmtp:(\d*) ([\S| ]*)"),
                    &["payload", "config"],
                    Some(Text("fmtp:%d %s")),
                ),
                rule(
                    Name("control"),
                    Some(r"^control:(.*)"),
                    &[],
                    Some(Text("control:%s")),
                ),
                rule(
                    Name("rtcp"),
                    Some(r"^rtcp:(\d*)(?: (\S*) IP(\d) (\S*))?"),
                    &["port", "netType", "ipVer", "address"],
                    Some(Dynamic(|o| {
                        if present(o, "address") {
                            "rtcp:%d %s IP%d %s".into()
                        } else {
                            "rtcp:%d".into()
                        }
                    })),
                ),
                rule(
                    Push("rtcpFbTrrInt"),
                    Some(r"^rtcp-fb:(\*|\d*) trr-int (\d*)"),
                    &["payload", "value"],
                    Some(Text("rtcp-fb:%s trr-int %d")),
                ),
                rule(
                    Push("rtcpFb"),
                    Some(r"^rtcp-fb:(\*|\d*) ([\w_-]*)(?: ([\w_-]*))?"),
                    &["payload", "type", "subtype"],
                    Some(Dynamic(|o| {
                        if present(o, "subtype") {
                            "rtcp-fb:%s %s %s".into()
                        } else {
                            "rtcp-fb:%s %s".into()
                        }
                    })),
                ),
                rule(
                    Push("ext"),
                    Some(
                        r"^extmap:(\d+)(?:/(\w+))?(?: (urn:ietf:params:rtp-hdrext:encrypt))? (\S*)(?: (\S*))?",
                    ),
                    &["value", "direction", "encrypt-uri", "uri", "config"],
                    Some(Dynamic(|o| {
                        let mut format = String::from("extmap:%d");
                        format += if truthy(o, "direction") { "/%s" } else { "%v" };
                        format += if truthy(o, "encrypt-uri") {
                            " %s"
                        } else {
                            "%v"
                        };
                        format += " %s";
                        if truthy(o, "config") {
                            format += " %s";
                        }
                        format
                    })),
                ),
                rule(
                    Name("extmapAllowMixed"),
                    Some(r"^(extmap-allow-mixed)"),
                    &[],
                    None,
                ),
                rule(
                    Push("crypto"),
                    Some(r"^crypto:(\d*) ([\w_]*) (\S*)(?: (\S*))?"),
                    &["id", "suite", "config", "sessionConfig"],
                    Some(Dynamic(|o| {
                        if present(o, "sessionConfig") {
                            "crypto:%d %s %s %s".into()
                        } else {
                            "crypto:%d %s %s".into()
                        }
                    })),
                ),
                rule(
                    Name("setup"),
                    Some(r"^setup:(\w*)"),
                    &[],
                    Some(Text("setup:%s")),
                ),
                rule(
                    Name("connectionType"),
                    Some(r"^connection:(new|existing)"),
                    &[],
                    Some(Text("connection:%s")),
                ),
                rule(
                    Name("mid"),
                    Some(r"^mid:([^\s]*)"),
                    &[],
                    Some(Text("mid:%s")),
                ),
                rule(
                    Push("msid"),
                    Some(r"^msid:([\w-]+)(?: ([\w-]+))?"),
                    &["id", "appdata"],
                    Some(Text("msid:%s %s")),
                ),
                rule(
                    Name("ptime"),
                    Some(r"^ptime:(\d*(?:\.\d*)*)"),
                    &[],
                    Some(Text("ptime:%d")),
                ),
                rule(
                    Name("maxptime"),
                    Some(r"^maxptime:(\d*(?:\.\d*)*)"),
                    &[],
                    Some(Text("maxptime:%d")),
                ),
                rule(
                    Name("direction"),
                    Some(r"^(sendrecv|recvonly|sendonly|inactive)"),
                    &[],
                    None,
                ),
                rule(Name("icelite"), Some(r"^(ice-lite)"), &[], None),
                rule(
                    Name("iceUfrag"),
                    Some(r"^ice-ufrag:(\S*)"),
                    &[],
                    Some(Text("ice-ufrag:%s")),
                ),
                rule(
                    Name("icePwd"),
                    Some(r"^ice-pwd:(\S*)"),
                    &[],
                    Some(Text("ice-pwd:%s")),
                ),
                rule(
                    Name("fingerprint"),
                    Some(r"^fingerprint:(\S*) (\S*)"),
                    &["type", "hash"],
                    Some(Text("fingerprint:%s %s")),
                ),
                rule(
                    Push("candidates"),
                    Some(
                        r"^candidate:(\S*) (\d*) (\S*) (\d*) (\S*) (\d*) typ (\S*)(?: raddr (\S*) rport (\d*))?(?: tcptype (\S*))?(?: generation (\d*))?(?: network-id (\d*))?(?: network-cost (\d*))?",
                    ),
                    &[
                        "foundation",
                        "component",
                        "transport",
                        "priority",
                        "ip",
                        "port",
                        "type",
                        "raddr",
                        "rport",
                        "tcptype",
                        "generation",
                        "network-id",
                        "network-cost",
                    ],
                    Some(Dynamic(|o| {
                        let mut format = String::from("candidate:%s %d %s %d %s %d typ %s");
                        format += if present(o, "raddr") {
                            " raddr %s rport %d"
                        } else {
                            "%v%v"
                        };
                        format += if present(o, "tcptype") {
                            " tcptype %s"
                        } else {
                            "%v"
                        };
                        if present(o, "generation") {
                            format += " generation %d";
                        }
                        format += if present(o, "network-id") {
                            " network-id %d"
                        } else {
                            "%v"
                        };
                        format += if present(o, "network-cost") {
                            " network-cost %d"
                        } else {
                            "%v"
                        };
                        format
                    })),
                ),
                rule(
                    Name("endOfCandidates"),
                    Some(r"^(end-of-candidates)"),
                    &[],
                    None,
                ),
                rule(
                    Name("remoteCandidates"),
                    Some(r"^remote-candidates:(.*)"),
                    &[],
                    Some(Text("remote-candidates:%s")),
                ),
                rule(
                    Name("iceOptions"),
                    Some(r"^ice-options:(\S*)"),
                    &[],
                    Some(Text("ice-options:%s")),
                ),
                rule(
                    Push("ssrcs"),
                    Some(r"^ssrc:(\d*) ([\w_-]*)(?::(.*))?"),
                    &["id", "attribute", "value"],
                    Some(Dynamic(|o| {
                        let mut format = String::from("ssrc:%d");
                        if present(o, "attribute") {
                            format += " %s";
                            if present(o, "value") {
                                format += ":%s";
                            }
                        }
                        format
                    })),
                ),
                rule(
                    Push("ssrcGroups"),
                    Some(r"^ssrc-group:([\x21\x23\x24\x25\x26\x27\x2A\x2B\x2D\x2E\w]*) (.*)"),
                    &["semantics", "ssrcs"],
                    Some(Text("ssrc-group:%s %s")),
                ),
                rule(
                    Name("msidSemantic"),
                    Some(r"^msid-semantic:\s?(\w*) (\S*)"),
                    &["semantic", "token"],
                    Some(Text("msid-semantic: %s %s")),
                ),
                rule(
                    Push("groups"),
                    Some(r"^group:(\w*) (.*)"),
                    &["type", "mids"],
                    Some(Text("group:%s %s")),
                ),
                rule(Name("rtcpMux"), Some(r"^(rtcp-mux)"), &[], None),
                rule(Name("rtcpRsize"), Some(r"^(rtcp-rsize)"), &[], None),
                rule(
                    Name("sctpmap"),
                    Some(r"^sctpmap:([\w_/]*) (\S*)(?: (\S*))?"),
                    &["sctpmapNumber", "app", "maxMessageSize"],
                    Some(Dynamic(|o| {
                        if present(o, "maxMessageSize") {
                            "sctpmap:%s %s %s".into()
                        } else {
                            "sctpmap:%s %s".into()
                        }
                    })),
                ),
                rule(
                    Name("xGoogleFlag"),
                    Some(r"^x-google-flag:([^\s]*)"),
                    &[],
                    Some(Text("x-google-flag:%s")),
                ),
                rule(
                    Push("rids"),
                    Some(r"^rid:([\d\w]+) (\w+)(?: ([\S| ]*))?"),
                    &["id", "direction", "params"],
                    Some(Dynamic(|o| {
                        if truthy(o, "params") {
                            "rid:%s %s %s".into()
                        } else {
                            "rid:%s %s".into()
                        }
                    })),
                ),
                rule(
                    Push("imageattrs"),
                    Some(concat!(
                        r"^imageattr:(\d+|\*)",
                        r"[\s\t]+(send|recv)[\s\t]+(\*|\[\S+\](?:[\s\t]+\[\S+\])*)",
                        r"(?:[\s\t]+(recv|send)[\s\t]+(\*|\[\S+\](?:[\s\t]+\[\S+\])*))?",
                    )),
                    &["pt", "dir1", "attrs1", "dir2", "attrs2"],
                    Some(Dynamic(|o| {
                        let mut format = String::from("imageattr:%s %s %s");
                        if truthy(o, "dir2") {
                            format += " %s %s";
                        }
                        format
                    })),
                ),
                rule(
                    Name("simulcast"),
                    Some(concat!(
                        r"^simulcast:",
                        r"(send|recv) ([a-zA-Z0-9\-_~;,]+)",
                        r"(?:\s?(send|recv) ([a-zA-Z0-9\-_~;,]+))?",
                        r"$",
                    )),
                    &["dir1", "list1", "dir2", "list2"],
                    Some(Dynamic(|o| {
                        let mut format = String::from("simulcast:%s %s");
                        if truthy(o, "dir2") {
                            format += " %s %s";
                        }
                        format
                    })),
                ),
                rule(
                    Name("simulcast_03"),
                    Some(r"^simulcast:[\s\t]+([\S+\s\t]+)$"),
                    &["value"],
                    Some(Text("simulcast: %s")),
                ),
                rule(
                    Name("framerate"),
                    Some(r"^framerate:(\d+(?:$|\.\d+))"),
                    &[],
                    Some(Text("framerate:%s")),
                ),
                rule(
                    Name("sourceFilter"),
                    Some(r"^source-filter: *(excl|incl) (\S*) (IP4|IP6|\*) (\S*) (.*)"),
                    &[
                        "filterMode",
                        "netType",
                        "addressTypes",
                        "destAddress",
                        "srcList",
                    ],
                    Some(Text("source-filter: %s %s %s %s %s")),
                ),
                rule(Name("bundleOnly"), Some(r"^(bundle-only)"), &[], None),
                rule(
                    Name("label"),
                    Some(r"^label:(.+)"),
                    &[],
                    Some(Text("label:%s")),
                ),
                rule(
                    Name("sctpPort"),
                    Some(r"^sctp-port:(\d+)$"),
                    &[],
                    Some(Text("sctp-port:%s")),
                ),
                rule(
                    Name("maxMessageSize"),
                    Some(r"^max-message-size:(\d+)$"),
                    &[],
                    Some(Text("max-message-size:%s")),
                ),
                rule(
                    Push("tsRefClocks"),
                    Some(r"^ts-refclk:([^\s=]*)(?:=(\S*))?"),
                    &["clksrc", "clksrcExt"],
                    Some(Dynamic(|o| {
                        let mut format = String::from("ts-refclk:%s");
                        if present(o, "clksrcExt") {
                            format += "=%s";
                        }
                        format
                    })),
                ),
                rule(
                    Name("mediaClk"),
                    Some(r"^mediaclk:(?:id=(\S*))? *([^\s=]*)(?:=(\S*))?(?: *rate=(\d+)/(\d+))?"),
                    &[
                        "id",
                        "mediaClockName",
                        "mediaClockValue",
                        "rateNumerator",
                        "rateDenominator",
                    ],
                    Some(Dynamic(|o| {
                        let mut format = String::from("mediaclk:");
                        format += if present(o, "id") { "id=%s %s" } else { "%v%s" };
                        if present(o, "mediaClockValue") {
                            format += "=%s";
                        }
                        if present(o, "rateNumerator") {
                            format += " rate=%s";
                        }
                        if present(o, "rateDenominator") {
                            format += "/%s";
                        }
                        format
                    })),
                ),
                rule(
                    Name("keywords"),
                    Some(r"^keywds:(.+)$"),
                    &[],
                    Some(Text("keywds:%s")),
                ),
                rule(
                    Name("content"),
                    Some(r"^content:(.+)"),
                    &[],
                    Some(Text("content:%s")),
                ),
                rule(
                    Name("bfcpFloorCtrl"),
                    Some(r"^floorctrl:(c-only|s-only|c-s)"),
                    &[],
                    Some(Text("floorctrl:%s")),
                ),
                rule(
                    Name("bfcpConfId"),
                    Some(r"^confid:(\d+)"),
                    &[],
                    Some(Text("confid:%s")),
                ),
                rule(
                    Name("bfcpUserId"),
                    Some(r"^userid:(\d+)"),
                    &[],
                    Some(Text("userid:%s")),
                ),
                rule(
                    Name("bfcpFloorId"),
                    Some(r"^floorid:(.+) (?:m-stream|mstrm):(.+)"),
                    &["id", "mStream"],
                    Some(Text("floorid:%s mstrm:%s")),
                ),
                // any a= that is not understood is kept verbatim
                rule(Push("invalid"), None, &["value"], None),
            ],
        ),
    ]
});

fn rules_for(line_type: char) -> &'static [Rule] {
    GRAMMAR
        .iter()
        .find(|(kind, _)| *kind == line_type)
        .map(|(_, rules)| rules.as_slice())
        .unwrap_or(&[])
}

/// JavaScript `String(n)` for the values SDP contains
pub(crate) fn js_number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 {
        return "0".into();
    }

    if n.fract() == 0.0 && n.abs() < 1e21 {
        // JavaScript prints the shortest digits that round trip, padded with zeros, so
        // 2^60 prints as 1152921504606847000 and not as its exact value
        let scientific = format!("{:e}", n.abs());
        let (mantissa, exponent) = scientific.split_once('e').expect("scientific notation");
        let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
        let exponent: usize = exponent.parse().expect("integer exponent");
        let zeros = (exponent + 1).saturating_sub(digits.len());
        let sign = if n < 0.0 { "-" } else { "" };

        return format!("{sign}{digits}{}", "0".repeat(zeros));
    }

    format!("{n}")
}

/// JavaScript `Number(text)`, limited to what SDP values look like
fn js_parse_number(text: &str) -> f64 {
    let trimmed = text.trim();

    if trimmed.is_empty() {
        return 0.0;
    }

    let valid = trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'));

    if !valid {
        return f64::NAN;
    }

    trimmed.parse().unwrap_or(f64::NAN)
}

pub(crate) fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_992.0 {
        if n < 0.0 {
            return Value::Number(Number::from(n as i64));
        }
        return Value::Number(Number::from(n as u64));
    }

    Number::from_f64(n)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// sdp-transform's `toIntIfInt`: a number only if JavaScript prints it back unchanged
pub(crate) fn to_int_if_int(text: &str) -> Value {
    let number = js_parse_number(text);

    if js_number_to_string(number) == text {
        number_value(number)
    } else {
        Value::String(text.to_owned())
    }
}

/// JavaScript `String(value)`; `None` is `undefined`
pub(crate) fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(number)) => js_number_to_string(number.as_f64().unwrap_or(f64::NAN)),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

fn js_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(value)) => f64::from(u8::from(*value)),
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(text)) => js_parse_number(text),
        Some(_) => f64::NAN,
    }
}

/// sdp-transform's customised `util.format`: `%s`, `%d`, `%v` (consume and print nothing)
/// and `%%`, each of which consumes one argument
fn format(template: &str, args: &[Option<&Value>]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut next = 0;
    let mut chars = template.chars().peekable();

    while let Some(c) = chars.next() {
        let directive = match (c, chars.peek()) {
            ('%', Some(&d)) if matches!(d, 's' | 'd' | 'v' | '%') => d,
            _ => {
                output.push(c);
                continue;
            }
        };

        chars.next();

        if next >= args.len() {
            output.push('%');
            output.push(directive);
            continue;
        }

        let arg = args[next];
        next += 1;

        match directive {
            '%' => output.push('%'),
            's' => output += &js_string(arg),
            'd' => output += &js_number_to_string(js_number(arg)),
            _ => {}
        }
    }

    output
}

fn attach_properties(captures: &regex::Captures, location: &mut Object, rule: &Rule) {
    if let (Target::Name(name), true) = (rule.target, rule.names.is_empty()) {
        let value = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        location.insert(name.into(), to_int_if_int(value));
        return;
    }

    for (index, name) in rule.names.iter().enumerate() {
        if let Some(found) = captures.get(index + 1) {
            location.insert((*name).into(), to_int_if_int(found.as_str()));
        }
    }
}

fn parse_reg(rule: &Rule, location: &mut Object, content: &str) {
    let Some(captures) = rule.reg.captures(content) else {
        return;
    };

    match rule.target {
        Target::Push(key) => {
            let mut element = Object::new();

            attach_properties(&captures, &mut element, rule);

            let list = location
                .entry(key)
                .or_insert_with(|| Value::Array(Vec::new()));

            if let Value::Array(items) = list {
                items.push(Value::Object(element));
            }
        }
        Target::Name(name) if !rule.names.is_empty() => {
            let entry = location
                .entry(name)
                .or_insert_with(|| Value::Object(Object::new()));

            if let Value::Object(object) = entry {
                attach_properties(&captures, object, rule);
            }
        }
        Target::Name(_) | Target::Root => attach_properties(&captures, location, rule),
    }
}

static LINE_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r\n|\r|\n").unwrap());

/// `sdpTransform.parse`
pub fn parse(sdp: &str) -> Value {
    let mut session = Object::new();
    let mut media: Vec<Object> = Vec::new();

    for line in LINE_BREAK.split(sdp) {
        let mut chars = line.chars();
        let (Some(line_type), Some('=')) = (chars.next(), chars.next()) else {
            continue;
        };

        if !line_type.is_ascii_lowercase() {
            continue;
        }

        let content = &line[2..];

        if line_type == 'm' {
            let mut object = Object::new();
            object.insert("rtp".into(), Value::Array(Vec::new()));
            object.insert("fmtp".into(), Value::Array(Vec::new()));
            media.push(object);
        }

        let location = match media.last_mut() {
            Some(object) => object,
            None => &mut session,
        };

        if let Some(rule) = rules_for(line_type)
            .iter()
            .find(|rule| rule.reg.is_match(content))
        {
            parse_reg(rule, location, content);
        }
    }

    session.insert(
        "media".into(),
        Value::Array(media.into_iter().map(Value::Object).collect()),
    );

    Value::Object(session)
}

/// `sdpTransform.parseParams`, used for `a=fmtp` configs
pub fn parse_params(text: &str) -> Object {
    static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r";\s?").unwrap());

    let mut params = Object::new();

    for expression in SEPARATOR.split(text) {
        match expression.split_once('=') {
            Some((key, value)) if !value.is_empty() => {
                params.insert(key.into(), to_int_if_int(value));
            }
            _ if expression.len() > 1 => {
                // JavaScript stores `undefined`, which JSON drops; null is the closest
                params.insert(expression.trim_end_matches('=').into(), Value::Null);
            }
            _ => {}
        }
    }

    params
}

fn make_line(line_type: char, rule: &Rule, location: &Object) -> String {
    let template = match rule.format {
        Format::Text(text) => text.to_owned(),
        Format::Dynamic(build) => match rule.target {
            Target::Name(name) => match location.get(name) {
                Some(Value::Object(object)) => build(object),
                _ => build(&Object::new()),
            },
            Target::Push(_) | Target::Root => build(location),
        },
    };

    let template = format!("{line_type}={template}");

    let args: Vec<Option<&Value>> = if rule.names.is_empty() {
        match rule.target {
            Target::Name(name) => vec![location.get(name)],
            _ => vec![None],
        }
    } else {
        rule.names
            .iter()
            .map(|field| match rule.target {
                Target::Name(name) => location.get(name).and_then(|object| object.get(*field)),
                Target::Push(_) | Target::Root => location.get(*field),
            })
            .collect()
    };

    format(&template, &args)
}

fn write_lines(line_type: char, location: &Object, lines: &mut Vec<String>) {
    for rule in rules_for(line_type) {
        match rule.target {
            Target::Name(name) if present(location, name) => {
                lines.push(make_line(line_type, rule, location));
            }
            Target::Push(key) if present(location, key) => {
                if let Some(Value::Array(items)) = location.get(key) {
                    for item in items {
                        if let Value::Object(element) = item {
                            lines.push(make_line(line_type, rule, element));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// `sdpTransform.write`
pub fn write(session: &Value) -> String {
    let mut session = session.as_object().cloned().unwrap_or_default();

    if !present(&session, "version") {
        session.insert("version".into(), Value::from(0));
    }
    if !present(&session, "name") {
        session.insert("name".into(), Value::from(" "));
    }

    let mut media: Vec<Object> = match session.get("media") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|m| m.as_object().cloned())
            .collect(),
        _ => Vec::new(),
    };

    for m in &mut media {
        if !present(m, "payloads") {
            m.insert("payloads".into(), Value::from(""));
        }
    }

    let mut lines = Vec::new();

    for line_type in [
        'v', 'o', 's', 'i', 'u', 'e', 'p', 'c', 'b', 't', 'r', 'z', 'a',
    ] {
        write_lines(line_type, &session, &mut lines);
    }

    let m_rule = &rules_for('m')[0];

    for m in &media {
        lines.push(make_line('m', m_rule, m));

        for line_type in ['i', 'c', 'b', 'a'] {
            write_lines(line_type, m, &mut lines);
        }
    }

    lines.join("\r\n") + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_follow_javascript() {
        assert_eq!(to_int_if_int("111"), json!(111));
        assert_eq!(to_int_if_int("007"), json!("007"));
        assert_eq!(to_int_if_int("1.5"), json!(1.5));
        assert_eq!(to_int_if_int("abc"), json!("abc"));
        assert_eq!(to_int_if_int(""), json!(""));
        // too big to round trip through a double, so it stays text, as in JavaScript
        assert_eq!(
            to_int_if_int("1152921504606846976"),
            json!("1152921504606846976")
        );
        assert_eq!(
            js_number_to_string(1152921504606846976.0),
            "1152921504606847000"
        );
    }

    #[test]
    fn parses_params_like_sdp_transform() {
        let params = parse_params("minptime=10;useinbandfec=1; stereo=0");

        assert_eq!(
            Value::Object(params),
            json!({ "minptime": 10, "useinbandfec": 1, "stereo": 0 })
        );
    }

    #[test]
    fn round_trips_an_audio_offer() {
        let sdp = "v=0\r\n\
o=- 4611731400430051336 2 IN IP4 127.0.0.1\r\n\
s=-\r\n\
t=0 0\r\n\
a=group:BUNDLE 0\r\n\
a=extmap-allow-mixed\r\n\
a=msid-semantic: WMS\r\n\
m=audio 9 UDP/TLS/RTP/SAVPF 111 63\r\n\
c=IN IP4 0.0.0.0\r\n\
a=rtcp:9 IN IP4 0.0.0.0\r\n\
a=ice-ufrag:abcd\r\n\
a=ice-pwd:0123456789abcdefghijklmn\r\n\
a=ice-options:trickle\r\n\
a=fingerprint:sha-256 AA:BB:CC\r\n\
a=setup:actpass\r\n\
a=mid:0\r\n\
a=extmap:1 urn:ietf:params:rtp-hdrext:ssrc-audio-level\r\n\
a=sendonly\r\n\
a=msid:- 7a1b\r\n\
a=rtcp-mux\r\n\
a=rtcp-rsize\r\n\
a=rtpmap:111 opus/48000/2\r\n\
a=rtcp-fb:111 transport-cc\r\n\
a=fmtp:111 minptime=10;useinbandfec=1\r\n\
a=rtpmap:63 red/48000/2\r\n\
a=fmtp:63 111/111\r\n\
a=ssrc:1234 cname:xyz\r\n\
a=ssrc:1234 msid:- 7a1b\r\n";

        let parsed = parse(sdp);
        let media = &parsed["media"][0];

        // the session id is too big for a double and stays text
        assert_eq!(parsed["origin"]["sessionId"], json!("4611731400430051336"));
        assert_eq!(media["type"], "audio");
        assert_eq!(
            media["rtp"][0],
            json!({ "payload": 111, "codec": "opus", "rate": 48000, "encoding": 2 })
        );
        assert_eq!(
            media["ssrcs"][0],
            json!({ "id": 1234, "attribute": "cname", "value": "xyz" })
        );
        assert_eq!(media["msid"][0], json!({ "id": "-", "appdata": "7a1b" }));
        assert_eq!(media["direction"], "sendonly");

        let written = write(&parsed);
        // a few lines move, since the writer emits in grammar order
        assert_eq!(parse(&written), parsed);
        assert!(written.contains("a=fmtp:111 minptime=10;useinbandfec=1\r\n"));
        // without a token the regex backtracks to an empty semantic, as it does in
        // JavaScript, so the line comes back with two spaces
        assert!(written.contains("a=msid-semantic:  WMS\r\n"));
    }
}
