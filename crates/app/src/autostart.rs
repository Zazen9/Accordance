//! Per-user sign-in startup for the packaged desktop clients.

use std::{io, path::PathBuf};

use crate::{prefs::Preferences, update::Install};

pub fn executable() -> Option<PathBuf> {
    match crate::update::install_kind() {
        Install::AppImage(path) if path.is_absolute() => Some(path),
        Install::WindowsInstaller => std::env::current_exe().ok(),
        _ => None,
    }
}

pub fn initialize(preferences: &mut Preferences) {
    if preferences.startup_initialized {
        return;
    }
    let Some(executable) = executable() else {
        return;
    };
    match is_registered().and_then(|registered| {
        if registered {
            Ok(())
        } else {
            set_registered(Some(executable))
        }
    }) {
        Ok(()) => {
            preferences.startup_initialized = true;
            preferences.save();
        }
        Err(error) => eprintln!("could not enable Accordance sign-in startup: {error}"),
    }
}

#[cfg(target_os = "linux")]
pub use linux::{is_registered, set_registered};
#[cfg(windows)]
pub use windows::{is_registered, set_registered};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{fs, io::Write, path::Path};

    fn entry_path() -> io::Result<PathBuf> {
        let config = dirs::config_dir()
            .ok_or_else(|| io::Error::other("Could not find the user configuration directory."))?;
        Ok(config.join("autostart/org.accordance.Accordance.desktop"))
    }

    pub fn is_registered() -> io::Result<bool> {
        registered_at(&entry_path()?)
    }

    fn registered_at(path: &Path) -> io::Result<bool> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(text.lines().any(|line| line.starts_with("Exec="))
                && !text.lines().any(|line| {
                    line == "Hidden=true" || line == "X-GNOME-Autostart-enabled=false"
                })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn desktop_entry(executable: &Path) -> io::Result<String> {
        let path = executable
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or_else(|| {
                io::Error::other("The AppImage path cannot be used in a startup entry.")
            })?;
        let mut command = String::from("\"");
        for char in path.chars() {
            match char {
                '\\' => command.push_str(r"\\\\"),
                '"' | '\x60' | '$' => {
                    command.push_str(r"\\");
                    command.push(char);
                }
                '%' => command.push_str("%%"),
                char => command.push(char),
            }
        }
        command.push('"');
        Ok(format!(
            "[Desktop Entry]\nType=Application\nName=Accordance\nExec={command}\nIcon=accordance\nTerminal=false\n"
        ))
    }

    pub fn set_registered(executable: Option<PathBuf>) -> io::Result<()> {
        set_registered_at(&entry_path()?, executable.as_deref())
    }

    fn set_registered_at(path: &Path, executable: Option<&Path>) -> io::Result<()> {
        let Some(executable) = executable else {
            return match fs::remove_file(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        };

        let contents = desktop_entry(executable)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("No autostart directory."))?;
        fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(contents.as_bytes())?;
        temporary.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn desktop_entry_quotes_spaces_and_reserved_characters() {
            let entry = desktop_entry(Path::new(r#"/home/user/My $App\100%.AppImage"#)).unwrap();
            assert!(entry.contains(r#"Exec="/home/user/My \\$App\\\\100%%.AppImage""#));
            assert!(desktop_entry(Path::new("/tmp/bad\nName.AppImage")).is_err());
        }

        #[test]
        fn installs_and_removes_the_user_startup_entry() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir
                .path()
                .join("autostart/org.accordance.Accordance.desktop");
            let executable = Path::new("/home/user/Applications/Accordance.AppImage");
            assert!(!registered_at(&path).unwrap());
            set_registered_at(&path, Some(executable)).unwrap();
            assert!(registered_at(&path).unwrap());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                desktop_entry(executable).unwrap()
            );
            set_registered_at(&path, None).unwrap();
            set_registered_at(&path, None).unwrap();
            assert!(!registered_at(&path).unwrap());
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use ::windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR},
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        core::{PCWSTR, w},
    };
    use std::os::windows::ffi::OsStrExt;

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("Accordance");

    fn registry_result(status: WIN32_ERROR) -> io::Result<()> {
        match status {
            ERROR_SUCCESS => Ok(()),
            other => Err(io::Error::from_raw_os_error(other.0 as i32)),
        }
    }

    pub fn is_registered() -> io::Result<bool> {
        let mut bytes = 0;
        // The size-only query uses a valid output pointer and no data buffer.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(false),
            status => registry_result(status).map(|()| bytes > 2),
        }
    }

    pub fn set_registered(executable: Option<PathBuf>) -> io::Result<()> {
        let Some(executable) = executable else {
            // Only remove the Run value owned by this application.
            let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
            return match status {
                ERROR_FILE_NOT_FOUND => Ok(()),
                status => registry_result(status),
            };
        };

        let quote = u16::from(b'"');
        let command: Vec<u16> = std::iter::once(quote)
            .chain(executable.as_os_str().encode_wide())
            .chain([quote, 0])
            .collect();
        if command.len() > 260 {
            return Err(io::Error::other(
                "The installed path is too long for Windows sign-in startup.",
            ));
        }
        // The quoted, terminated UTF-16 buffer stays valid across the call.
        registry_result(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        })
    }
}
