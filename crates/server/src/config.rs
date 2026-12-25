//! Where the data lives and `config.ini`, with the reference server's rules
//! (`helpers/paths.ts`, `config.ts`): `ACCORDANCE_DATA_PATH` (or the legacy
//! `SHARKORD_DATA_PATH`), else `<app data>/accordance`, keeping an existing
//! `<app data>/sharkord`. `config.ini` is read over the defaults (and created when
//! missing), and `ACCORDANCE_*` environment variables override it. S1 uses `server` and `webRtc`;
//! the other sections are kept as they are so nothing in an existing file is lost.

use ini::Ini;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Paths {
    pub data: PathBuf,
    /// uploaded files (`public`, `tmp`, `uploads`): `ACCORDANCE_STORAGE_PATH`, else the
    /// data folder, so files can live on their own volume
    pub storage: PathBuf,
    pub db: PathBuf,
    pub backups: PathBuf,
    pub config_ini: PathBuf,
    /// stored files, served at `/public`
    pub public: PathBuf,
    /// uploads waiting to be saved
    pub tmp: PathBuf,
    /// uploads while they arrive
    pub uploads: PathBuf,
}

impl Paths {
    pub fn resolve() -> Result<Self, String> {
        let data = data_path()?;
        let storage = env::var("ACCORDANCE_STORAGE_PATH")
            .ok()
            .filter(|path| !path.is_empty())
            .map_or_else(|| data.clone(), PathBuf::from);
        let paths = Self::with_storage(data, storage);

        for dir in [
            &paths.data,
            &paths.backups,
            &paths.data.join("logs"),
            &paths.public,
            &paths.tmp,
            &paths.uploads,
        ] {
            fs::create_dir_all(dir)
                .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        }

        Ok(paths)
    }

    pub(crate) fn with_storage(data: PathBuf, storage: PathBuf) -> Self {
        Self {
            db: data.join("db.sqlite"),
            backups: data.join("backups"),
            config_ini: data.join("config.ini"),
            public: storage.join("public"),
            tmp: storage.join("tmp"),
            uploads: storage.join("uploads"),
            storage,
            data,
        }
    }
}

fn data_path() -> Result<PathBuf, String> {
    for name in ["ACCORDANCE_DATA_PATH", "SHARKORD_DATA_PATH"] {
        if let Ok(path) = env::var(name)
            && !path.is_empty()
        {
            return Ok(PathBuf::from(path));
        }
    }

    // the reference server's getAppDataPath: %APPDATA%, ~/Library/Application Support,
    // or $XDG_CONFIG_HOME / ~/.config
    let app_data = dirs::config_dir().ok_or("no application data directory")?;
    let data = app_data.join("accordance");
    let legacy = app_data.join("sharkord");

    if !data.exists() && legacy.exists() {
        return Ok(legacy);
    }

    Ok(data)
}

#[derive(Debug, Clone)]
pub struct Config {
    pub server: ServerConfig,
    pub web_rtc: WebRtcConfig,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub backup_database: bool,
    pub trusted_proxies: Vec<crate::client_address::ProxyRange>,
    pub rate_limiters_enabled: bool,
    /// plain HTTP from public addresses that did not come through a trusted proxy
    pub allow_insecure_http: bool,
}

#[derive(Debug, Clone)]
pub struct WebRtcConfig {
    /// UDP and TCP, shared by every transport
    pub port: u16,
    pub max_bitrate: u64,
    /// an IPv4 address or hostname to announce; empty looks the public address up
    pub announced_address: String,
    /// an extra address for LAN clients that cannot reach the public one
    pub internal_announced_address: Option<String>,
}

/// the reference defaults (`defaultConfig` in `config.ts`), in its section and key names
const DEFAULTS: &[(&str, &str, &str)] = &[
    ("server", "host", ""),
    ("server", "port", "4991"),
    ("server", "debug", "false"),
    ("server", "autoupdate", "false"),
    ("server", "backupDatabase", "true"),
    ("server", "maxRequestBodyBytes", "262144"),
    ("server", "rateLimitersEnabled", "true"),
    ("server", "allowInsecureHttp", "false"),
    ("webRtc", "port", "40000"),
    ("webRtc", "announcedAddress", ""),
    ("webRtc", "announcedAddressV6", ""),
    ("webRtc", "internalAnnouncedAddress", ""),
    ("webRtc", "maxBitrate", "30000000"),
];

/// a new `config.ini`: the reference's keys and defaults, each explained. Every value
/// can also be set with the `ACCORDANCE_*` environment variable named beside it. The
/// admin-panel settings (`[settings]`, `[storage]`) are added at the first start
const TEMPLATE: &str = "\
; Accordance server configuration.
; Lines starting with ; are comments. Restart the server after changing [server]
; or [webRtc]. [settings] and [storage] (added below at the first start) are
; the admin panel's settings: an edit here applies within a few seconds, and a change
; in the admin panel is written back here.

[server]
; Address to listen on; empty listens on every address. (ACCORDANCE_HOST)
host=
; HTTP port for the API, uploads and the live connection. (ACCORDANCE_PORT)
port=4991
; Extra logging. (ACCORDANCE_DEBUG)
debug=false
; Self-update; does not apply to the Docker image.
autoupdate=false
; Back the database up before migrating it. (ACCORDANCE_BACKUP_DATABASE)
backupDatabase=true
; Largest JSON request body, in bytes.
maxRequestBodyBytes=262144
; Request rate limits; their values are set in the admin panel. (ACCORDANCE_RATE_LIMITERS_ENABLED)
rateLimitersEnabled=true
; Web origins allowed to call the API; * allows any.
allowedOrigins[]=*
; Reverse proxies whose X-Forwarded-For and X-Forwarded-Proto headers are trusted:
; addresses or CIDR ranges, one per line. Put your reverse proxy's address here.
; (ACCORDANCE_TRUSTED_PROXIES, comma separated)
trustedProxies[]=127.0.0.1
trustedProxies[]=::1
trustedProxies[]=10.0.0.0/8
trustedProxies[]=172.16.0.0/12
trustedProxies[]=192.168.0.0/16
trustedProxies[]=fc00::/7
; Accept unencrypted HTTP from public addresses that did not come through a trusted
; proxy. Leave false: HTTPS belongs in front of the server (see docs/REVERSE_PROXY.md).
; Loopback and private network addresses are always allowed. (ACCORDANCE_ALLOW_INSECURE_HTTP)
allowInsecureHttp=false

[webRtc]
; UDP and TCP port for voice and video; publish it directly, not through the proxy.
; (ACCORDANCE_WEBRTC_PORT)
port=40000
; The server's DNS name, as clients reach it (for example chat.example.com). Voice
; and video connect to this name on the port above; each client looks it up itself.
; Required for calls from the internet: when empty, calls work on this machine only.
; (ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS)
announcedAddress=
announcedAddressV6=
; Extra address for clients on the server's own network. (ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS)
internalAnnouncedAddress=
; Highest video bitrate, in bits per second. (ACCORDANCE_WEBRTC_MAX_BITRATE)
maxBitrate=30000000
";

/// `applyEnvOverrides` in the reference server
const ENV_OVERRIDES: &[(&str, &str, &str)] = &[
    (
        "server",
        "rateLimitersEnabled",
        "ACCORDANCE_RATE_LIMITERS_ENABLED",
    ),
    ("server", "host", "ACCORDANCE_HOST"),
    (
        "server",
        "allowInsecureHttp",
        "ACCORDANCE_ALLOW_INSECURE_HTTP",
    ),
    ("server", "port", "ACCORDANCE_PORT"),
    ("server", "debug", "ACCORDANCE_DEBUG"),
    ("server", "backupDatabase", "ACCORDANCE_BACKUP_DATABASE"),
    ("webRtc", "port", "ACCORDANCE_WEBRTC_PORT"),
    ("webRtc", "maxBitrate", "ACCORDANCE_WEBRTC_MAX_BITRATE"),
    (
        "webRtc",
        "announcedAddress",
        "ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS",
    ),
    (
        "webRtc",
        "internalAnnouncedAddress",
        "ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS",
    ),
];

pub fn load(paths: &Paths) -> Result<Config, String> {
    let mut ini = read_ini(&paths.config_ini);

    // a missing file is created from the commented template. An existing one is read
    // but only its `[settings]` and `[storage]` lines are ever rewritten
    // (`settings_file.rs`), so both servers can share a volume
    if !paths.config_ini.exists() {
        if let Err(error) = crate::settings_file::create(&paths.config_ini, TEMPLATE) {
            tracing::warn!("config.ini not written: {error}");
        }
        ini = read_ini(&paths.config_ini);
    }

    for (section, key, value) in DEFAULTS {
        if ini.get_from(Some(*section), key).is_none() {
            ini.with_section(Some(*section)).set(*key, *value);
        }
    }

    for (section, key, variable) in ENV_OVERRIDES {
        if let Ok(value) = env::var(variable)
            && !value.is_empty()
        {
            ini.with_section(Some(*section)).set(*key, value);
        }
    }

    let get = |section: &str, key: &str| ini.get_from(Some(section), key).unwrap_or("");
    let number = |section: &str, key: &str| -> Result<u64, String> {
        get(section, key)
            .trim()
            .parse()
            .map_err(|_| format!("config: {section}.{key} must be a number"))
    };
    let port = |section: &str, key: &str| -> Result<u16, String> {
        u16::try_from(number(section, key)?)
            .map_err(|_| format!("config: {section}.{key} is not a valid port"))
    };
    let boolean = |section: &str, key: &str| -> Result<bool, String> {
        match get(section, key).trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(format!("config: {section}.{key} must be a boolean")),
        }
    };
    let rate_limiters_enabled = boolean("server", "rateLimitersEnabled")?;
    let allow_insecure_http = boolean("server", "allowInsecureHttp")?;
    let env_proxies = env::var("ACCORDANCE_TRUSTED_PROXIES").ok();
    let configured: Vec<_> = if let Some(value) = env_proxies.as_deref() {
        value.split(',').collect()
    } else if let Some(section) = ini.section(Some("server")) {
        let array: Vec<_> = section.get_all("trustedProxies[]").collect();
        if !array.is_empty() {
            array
        } else if let Some(value) = section.get("trustedProxies") {
            value.split(',').collect()
        } else {
            crate::client_address::DEFAULT_TRUSTED_PROXIES.to_vec()
        }
    } else {
        crate::client_address::DEFAULT_TRUSTED_PROXIES.to_vec()
    };

    Ok(Config {
        server: ServerConfig {
            host: get("server", "host").to_owned(),
            port: port("server", "port")?,
            backup_database: get("server", "backupDatabase") != "false",
            rate_limiters_enabled,
            allow_insecure_http,
            trusted_proxies: configured
                .into_iter()
                .filter_map(crate::client_address::ProxyRange::parse)
                .collect(),
        },
        web_rtc: WebRtcConfig {
            port: port("webRtc", "port")?,
            max_bitrate: number("webRtc", "maxBitrate")?,
            announced_address: get("webRtc", "announcedAddress").trim().to_owned(),
            internal_announced_address: Some(get("webRtc", "internalAnnouncedAddress").trim())
                .filter(|address| !address.is_empty())
                .map(str::to_owned),
        },
    })
}

fn read_ini(path: &Path) -> Ini {
    match Ini::load_from_file(path) {
        Ok(ini) => ini,
        Err(ini::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ini::new(),
        Err(error) => {
            tracing::error!("config.ini unreadable, using the defaults: {error}");
            Ini::new()
        }
    }
}
