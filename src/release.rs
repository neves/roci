use crate::{Result, REFERENCE_VERSION};
use std::{process::ExitCode, time::Duration};

pub enum Info {
    Latest,
    Notes,
}
impl Info {
    pub fn run(self) -> ExitCode {
        let url = match self {
            Self::Latest => "https://pypi.org/pypi/oci-cli/json",
            Self::Notes => "https://raw.githubusercontent.com/oracle/oci-cli/master/CHANGELOG.rst",
        };
        self.request(url)
    }

    fn request(self, url: &str) -> ExitCode {
        let text = match fetch(url, None) {
            Ok(text) => text,
            Err(err) => {
                let (source, code) = match self {
                    Self::Latest => ("Pypi", 2),
                    Self::Notes => ("Github", 0),
                };
                println!("Unable to access {source}. {err}");
                return ExitCode::from(code);
            }
        };
        match self {
            Self::Latest => match latest(&text) {
                Ok((output, status)) => {
                    print!("{output}");
                    ExitCode::from(status)
                }
                Err(e) => {
                    println!("Unexpected Error. {e}");
                    ExitCode::from(2)
                }
            },
            Self::Notes => {
                match notes(&text) {
                    Ok(output) => print!("{output}"),
                    Err(err) => eprintln!("{err}"),
                }
                ExitCode::SUCCESS
            }
        }
    }
}

fn fetch(url: &str, bundle: Option<String>) -> Result<String> {
    let agent =
        crate::transport::builder((Duration::from_secs(10), Duration::from_secs(30)), bundle)?
            .build();
    let response = agent.get(url).call()?;
    response.into_string().map_err(Into::into)
}

fn components(version: &str) -> std::result::Result<Vec<u32>, std::num::ParseIntError> {
    version.split('.').map(str::parse).collect()
}

fn latest(text: &str) -> Result<(String, u8)> {
    let data: serde_json::Value = serde_json::from_str(text)?;
    let version = data["info"]["version"]
        .as_str()
        .ok_or("missing info.version")?;
    let mut output = format!("{version}\n");
    let newer = components(version)? > components(REFERENCE_VERSION).unwrap();
    if newer {
        output.push_str(&format!("You are using OCI CLI version {REFERENCE_VERSION}, however version {version} is available. You should consider upgrading using https://docs.oracle.com/iaas/Content/API/SDKDocs/cliupgrading.htm\n"));
    }
    Ok((output, u8::from(newer)))
}

fn notes(text: &str) -> std::result::Result<String, String> {
    let mut output = String::new();
    for line in text.split_inclusive('\n') {
        if let Some((version, date)) = line.trim_end().split_once(" - ") {
            let version = version.trim_end();
            if version.contains('.')
                && components(version).is_ok()
                && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
            {
                if version == REFERENCE_VERSION {
                    if output.is_empty() {
                        return Ok(format!(
                            "Version {version} is up to date with latest release\n"
                        ));
                    }
                    output.push('\n');
                    return Ok(output);
                }
                if !output.is_empty() {
                    output.push('\n');
                }
                output.push_str(version);
                output.push('\n');
                continue;
            }
        }
        if !output.is_empty() {
            output.push_str(line);
        }
    }
    Err(format!("Version {REFERENCE_VERSION} not found"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changelog_stops_at_the_installed_release() {
        assert!(notes("3.98.0 - invalid date\n").is_err());
        let current = "3.98.0 - 2026-06-01\ncurrent\n";
        assert_eq!(
            notes(current).unwrap(),
            "Version 3.98.0 is up to date with latest release\n"
        );
        assert_eq!(notes("unreleased").unwrap_err(), "Version 3.98.0 not found");
        assert_eq!(notes(&format!("Title\n3.100.0 - 2026-09-01\r\nNew features\r\n\r\n3.99.0 - 2026-08-01\nMore\n{current}")).unwrap(),"3.100.0\nNew features\r\n\r\n\n3.99.0\nMore\n\n");
    }

    #[test]
    fn version_order_is_numeric() {
        assert_eq!(
            latest(r#"{"info":{"version":"3.9.0"}}"#).unwrap(),
            ("3.9.0\n".to_owned(), 0)
        );
        let (output, status) = latest(r#"{"info":{"version":"3.100.0"}}"#).unwrap();
        assert_eq!(status, 1);
        assert!(output.starts_with(
            "3.100.0\nYou are using OCI CLI version 3.98.0, however version 3.100.0 is available."
        ));
        for invalid in ["?", "{}", r#"{"info":{"version":"bad"}}"#] {
            assert!(latest(invalid).is_err());
        }
    }

    #[test]
    fn offline_release_http_responses() {
        assert!(fetch("https://example.invalid", Some("missing-bundle".into())).is_err());
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.server_addr());
        let handle = std::thread::spawn(move || {
            for (body, code) in [
                ("{}", 200),
                ("3.98.0 - 2026-05-01\n", 200),
                ("{}", 404),
                ("?", 200),
                ("bad", 200),
                (r#"{"info":{"version":"3.98.0"}}"#, 200),
            ] {
                let req = server
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                req.respond(tiny_http::Response::from_string(body).with_status_code(code))
                    .unwrap();
            }
        });
        for (kind, code) in [
            (Info::Latest, 2),
            (Info::Notes, 0),
            (Info::Latest, 2),
            (Info::Notes, 0),
            (Info::Latest, 2),
            (Info::Latest, 0),
        ] {
            assert_eq!(kind.request(&url), ExitCode::from(code));
        }
        handle.join().unwrap();
        assert_eq!(Info::Notes.request(&url), ExitCode::SUCCESS);
    }
}
