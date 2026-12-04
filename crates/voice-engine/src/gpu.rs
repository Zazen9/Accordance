//! Which GPU encodes a Linux screen share, and with what.
//!
//! Each render node in `/sys/class/drm` is read for its PCI vendor, its kernel driver and
//! whether the same GPU drives a connected display. Each GPU gets its own vendor's encoder:
//! NVENC for NVIDIA's driver, and VA-API on that GPU's render node for AMD, Intel and the
//! rest. The GPU showing the desktop is tried first, since it is the one in use and the
//! others may be asleep (a laptop's discrete GPU). libx264 stays the last resort.
//!
//! `ACCORDANCE_SCREEN_GPU` changes the order: `nvidia`, `amd` or `intel` puts that vendor
//! first, and a render node path (`/dev/dri/renderD129`) puts that GPU first.

use std::{
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other(u16),
}

impl Vendor {
    fn from_pci(id: u16) -> Self {
        match id {
            0x10de => Self::Nvidia,
            0x1002 => Self::Amd,
            0x8086 => Self::Intel,
            other => Self::Other(other),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Nvidia => "nvidia",
            Self::Amd => "amd",
            Self::Intel => "intel",
            Self::Other(_) => "other",
        }
    }
}

/// one GPU's render node
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gpu {
    /// `/dev/dri/renderD128` and so on
    pub node: String,
    pub vendor: Vendor,
    /// the kernel driver: `nvidia`, `nouveau`, `amdgpu`, `i915`, `xe`, ...
    pub driver: String,
    /// drives a connected display
    pub display: bool,
}

/// a way to encode H264 on the GPU
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    /// FFmpeg's `h264_vaapi` on this render node
    Vaapi(CString),
    /// FFmpeg's `h264_nvenc` on the NVIDIA GPU
    Nvenc,
}

impl Backend {
    pub fn describe(&self) -> String {
        match self {
            Self::Vaapi(node) => format!("h264_vaapi on {}", node.to_string_lossy()),
            Self::Nvenc => "h264_nvenc".into(),
        }
    }
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

/// the render nodes under `drm` (normally `/sys/class/drm`), in node order
fn detect_in(drm: &Path) -> Vec<Gpu> {
    let Ok(entries) = fs::read_dir(drm) else {
        return Vec::new();
    };
    let names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let device = |name: &str| fs::canonicalize(drm.join(name).join("device")).ok();
    // the PCI devices with a connected output: `card1-eDP-1/status` is "connected"
    let displaying: Vec<PathBuf> = names
        .iter()
        .filter(|name| name.starts_with("card") && name.contains('-'))
        .filter(|name| read(&drm.join(name).join("status")).as_deref() == Some("connected"))
        .filter_map(|name| device(name.split('-').next()?))
        .collect();
    let mut gpus: Vec<(u32, Gpu)> = names
        .iter()
        .filter_map(|name| {
            let minor = name.strip_prefix("renderD")?.parse::<u32>().ok()?;
            let path = device(name)?;
            let vendor = read(&path.join("vendor"))?;
            let vendor = u16::from_str_radix(vendor.trim_start_matches("0x"), 16).ok()?;
            let driver = fs::read_link(path.join("driver"))
                .ok()
                .and_then(|driver| Some(driver.file_name()?.to_str()?.to_owned()))
                .unwrap_or_default();

            Some((
                minor,
                Gpu {
                    node: format!("/dev/dri/{name}"),
                    vendor: Vendor::from_pci(vendor),
                    driver,
                    display: displaying.contains(&path),
                },
            ))
        })
        .collect();

    gpus.sort_by_key(|(minor, _)| *minor);
    gpus.into_iter().map(|(_, gpu)| gpu).collect()
}

/// the GPU encoders to try, best first, for `gpus` and the `ACCORDANCE_SCREEN_GPU` value
fn order(gpus: &[Gpu], preference: Option<&str>) -> Vec<Backend> {
    let rank = |gpu: &Gpu| {
        let preferred = preference.is_some_and(|wanted| {
            wanted == gpu.node || wanted.eq_ignore_ascii_case(gpu.vendor.name())
        });
        // preferred first, then the GPU showing the desktop; a stable sort keeps node order
        (!preferred, !gpu.display)
    };
    let mut gpus: Vec<&Gpu> = gpus.iter().collect();

    gpus.sort_by_key(|gpu| rank(gpu));

    let mut backends = Vec::new();

    for gpu in gpus {
        // NVIDIA's own driver encodes through NVENC; its VA-API driver only decodes.
        // nouveau and every other vendor go through VA-API on their own node
        let backend = if gpu.vendor == Vendor::Nvidia && gpu.driver == "nvidia" {
            Backend::Nvenc
        } else {
            match CString::new(gpu.node.clone()) {
                Ok(node) => Backend::Vaapi(node),
                Err(_) => continue,
            }
        };

        if !backends.contains(&backend) {
            backends.push(backend);
        }
    }

    backends
}

/// the GPU encoder that last worked, tried first next time so a reopen (a new bitrate,
/// a resized window) does not wake a GPU that cannot encode
static WORKING: Mutex<Option<Backend>> = Mutex::new(None);

/// the GPU encoders to try on this machine, best first; when sysfs says nothing, FFmpeg's
/// default VA-API device
pub(crate) fn backends() -> Vec<Backend> {
    let gpus = detect_in(Path::new("/sys/class/drm"));
    let preference = std::env::var("ACCORDANCE_SCREEN_GPU").ok();
    let mut backends = order(&gpus, preference.as_deref());

    if backends.is_empty() {
        backends.push(Backend::Vaapi(c"/dev/dri/renderD128".into()));
    }

    // what worked before goes first, unless the user asked for something else
    if preference.is_none()
        && let Some(working) = WORKING.lock().unwrap().clone()
        && let Some(at) = backends.iter().position(|backend| *backend == working)
    {
        let working = backends.remove(at);
        backends.insert(0, working);
    }

    backends
}

/// remembers the encoder that opened
pub(crate) fn worked(backend: &Backend) {
    let mut working = WORKING.lock().unwrap();

    if working.as_ref() != Some(backend) {
        tracing::info!(encoder = backend.describe(), "screen encoder");
        *working = Some(backend.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(node: &str, vendor: Vendor, driver: &str, display: bool) -> Gpu {
        Gpu {
            node: node.into(),
            vendor,
            driver: driver.into(),
            display,
        }
    }

    fn vaapi(node: &str) -> Backend {
        Backend::Vaapi(CString::new(node).unwrap())
    }

    #[test]
    fn each_vendor_gets_its_own_encoder_with_the_desktop_gpu_first() {
        // a hybrid laptop: NVIDIA asleep, Intel driving the panel
        let laptop = [
            gpu("/dev/dri/renderD128", Vendor::Nvidia, "nvidia", false),
            gpu("/dev/dri/renderD129", Vendor::Intel, "i915", true),
        ];

        assert_eq!(
            order(&laptop, None),
            [vaapi("/dev/dri/renderD129"), Backend::Nvenc]
        );
        assert_eq!(
            order(&laptop, Some("nvidia")),
            [Backend::Nvenc, vaapi("/dev/dri/renderD129")]
        );
        assert_eq!(
            order(&laptop, Some("/dev/dri/renderD129")),
            [vaapi("/dev/dri/renderD129"), Backend::Nvenc]
        );

        // a desktop with an AMD card showing the desktop and an Intel iGPU unused
        let desktop = [
            gpu("/dev/dri/renderD128", Vendor::Intel, "i915", false),
            gpu("/dev/dri/renderD129", Vendor::Amd, "amdgpu", true),
        ];

        assert_eq!(
            order(&desktop, None),
            [vaapi("/dev/dri/renderD129"), vaapi("/dev/dri/renderD128")]
        );

        // nouveau has no NVENC; it can only try VA-API
        let nouveau = [gpu("/dev/dri/renderD128", Vendor::Nvidia, "nouveau", true)];

        assert_eq!(order(&nouveau, None), [vaapi("/dev/dri/renderD128")]);
    }

    #[test]
    fn reads_vendor_driver_and_display_from_sysfs() {
        let root = std::env::temp_dir().join(format!("accordance-gpu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let pci = root.join("pci");
        let drm = root.join("drm");

        for (device, vendor, driver) in [("nv", "0x10de", "nvidia"), ("intel", "0x8086", "i915")] {
            fs::create_dir_all(pci.join(device)).unwrap();
            fs::create_dir_all(root.join("drivers").join(driver)).unwrap();
            fs::write(pci.join(device).join("vendor"), format!("{vendor}\n")).unwrap();
            std::os::unix::fs::symlink(
                root.join("drivers").join(driver),
                pci.join(device).join("driver"),
            )
            .unwrap();
        }
        for (name, device, status) in [
            ("renderD128", "nv", None),
            ("card1", "nv", None),
            ("card1-HDMI-A-1", "nv", Some("disconnected")),
            ("renderD129", "intel", None),
            ("card2", "intel", None),
            ("card2-eDP-1", "intel", Some("connected")),
        ] {
            fs::create_dir_all(drm.join(name)).unwrap();
            std::os::unix::fs::symlink(pci.join(device), drm.join(name).join("device")).unwrap();
            if let Some(status) = status {
                fs::write(drm.join(name).join("status"), format!("{status}\n")).unwrap();
            }
        }

        let gpus = detect_in(&drm);
        let _ = fs::remove_dir_all(&root);

        assert_eq!(
            gpus,
            [
                gpu("/dev/dri/renderD128", Vendor::Nvidia, "nvidia", false),
                gpu("/dev/dri/renderD129", Vendor::Intel, "i915", true),
            ]
        );
    }
}
