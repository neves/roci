//! Serializes tests that mutate process environment (profile/config
//! discovery) across the executable and command groups.

pub static PROFILE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct ProfileEnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl ProfileEnvGuard {
    pub fn new(names: &[&'static str]) -> Self {
        Self(
            names
                .iter()
                .map(|name| (*name, std::env::var_os(name)))
                .collect(),
        )
    }

    pub fn set(&self, name: &'static str, value: impl AsRef<std::ffi::OsStr>) {
        unsafe { std::env::set_var(name, value) };
    }

    pub fn remove(&self, name: &'static str) {
        unsafe { std::env::remove_var(name) };
    }
}

impl Drop for ProfileEnvGuard {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            if let Some(value) = value {
                unsafe { std::env::set_var(name, value) };
            } else {
                unsafe { std::env::remove_var(name) };
            }
        }
    }
}
