//! Reauthentication is a separate action. Never retry the interrupted operation.
use crate::Result;
use roci::session::{
    login::{Login, Session},
    reauthenticate_region,
    store::valid_profile,
};
use std::{
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
};
use zeroize::Zeroizing;

#[derive(Debug)]
pub struct Declined;
impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session renewal declined")
    }
}
impl std::error::Error for Declined {}

fn prompt(text: &str) -> Option<String> {
    print!("{text}");
    let _ = io::stdout().flush();
    let mut buffer = String::new();
    let n = io::stdin().read_line(&mut buffer).unwrap_or_default();
    (n > 0).then(|| buffer.trim_end_matches(['\n', '\r']).to_owned())
}

fn passphrase() -> Result<(Option<Zeroizing<String>>, bool)> {
    let secret = |msg| {
        crate::input::secret(msg)
            .map(Zeroizing::new)
            .map_err(|_| "Abort: ")
    };
    loop {
        let first =
            secret("Enter a passphrase for your private key (\"N/A\" for no passphrase): ")?;
        let second = secret("Repeat for confirmation: ")?;
        if *first != *second {
            println!("Error: The two entered values do not match.");
            continue;
        }
        if first.as_str() == "N/A" {
            return Ok((None, false));
        }
        let remember = roci::session::confirm(
            "Do you want to write your passphrase to the config file? (If not, you will need to enter it when prompted each time you run an oci command)",
            false,
            &mut prompt,
        )?;
        return Ok((Some(first), remember));
    }
}

fn launch(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    const DEFAULT: &str = "open";
    #[cfg(windows)]
    const DEFAULT: &str = "explorer.exe";
    #[cfg(not(any(windows, target_os = "macos")))]
    const DEFAULT: &str = "xdg-open";
    let program = std::env::var_os("BROWSER").unwrap_or(DEFAULT.into());
    Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub(crate) fn complete_login(login: Login) -> Result<Session> {
    if launch(login.url.as_str()) {
        println!("    Please switch to newly opened browser window to log in!");
        println!("    You can also open the following URL in a web browser window to continue:");
    } else {
        println!("    Open the following URL in a web browser window to continue:");
    }
    println!("{}", login.url);
    let _ = io::stdout().flush();
    login.finish().map_err(Into::into).inspect(|_| {
        println!("    Completed browser authentication process!");
    })
}

pub fn run(config: &Path, profile: &str, region: Option<&str>, protected: bool) -> Result<()> {
    println!("ERROR: This CLI session has expired, so it cannot currently be used to run commands");
    let Some(region) = reauthenticate_region(region, &mut prompt)? else {
        return Err(Declined.into());
    };
    if !valid_profile(profile) {
        return Err(format!("Invalid profile name '{profile}'").into());
    }
    let login = Login::start(&region, 8181)?;
    complete_login(login).and_then(|session| {
        let (pass, remember) = if protected { passphrase()? } else { (None, false) };
        crate::config::expand("~/.oci/sessions").and_then(|root| {
            session.persist(config, &root, profile, pass.as_ref().map(|s| s.as_str()), remember).map_err(Into::into)
        }).map(|_| {
            let path = config.display();
            println!("Config written to: {path}\n\n    Try out your newly created session credentials with the following example command:\n\n    oci iam region list --config-file {path} --profile {profile} --auth security_token\n");
            println!("Successfully re-authenticated your CLI session profile {profile}");
            println!("You can now re-run your command to use your re-authenticated profile");
        })
    })
}

#[test]
fn refusal_is_distinct_from_failed_authentication() {
    assert_eq!(Declined.to_string(), "Session renewal declined");
}
