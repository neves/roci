// Global options may be interleaved with service and group names. Scan them
// first, preserving their values and order, before resolving the command.
#[derive(Default)]
pub struct Invocation {
    pub version: bool,
    pub info: Option<crate::release::Info>,
    pub template: Option<String>,
    pub help: bool,
    pub rest: Vec<String>,
    pub global: Vec<String>,
    pub rc_file: Option<String>,
    pub profile: Option<String>,
}

pub fn scan(mut args: impl Iterator<Item = String>) -> Result<Invocation, String> {
    let mut invocation = Invocation::default();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg.as_str(), None),
        };
        let flag_type = include_str!("../data/global-options.txt")
            .lines()
            .find_map(|line| {
                line.split_once(' ')
                    .filter(|(name, _)| *name == flag)
                    .map(|(_, kind)| kind)
            });
        if flag_type == Some("value") {
            let value = match inline {
                Some(s) => s.to_owned(),
                None => args
                    .next()
                    .ok_or_else(|| format!("Error: Option '{flag}' requires an argument."))?,
            };
            match flag {
                "--cli-rc-file" | "--defaults-file" => invocation.rc_file = Some(value),
                "--profile" => invocation.profile = Some(value),
                "--generate-param-json-input" => invocation.template = Some(value),
                _ => invocation.global.extend([flag.to_owned(), value]),
            }
        } else if flag_type.is_some() {
            if inline.is_some() {
                return Err(format!("Error: Option '{flag}' does not take a value."));
            }
            match flag {
                "--version" | "-v" => invocation.version = true,
                "--latest-version" => invocation.info = Some(crate::release::Info::Latest),
                "--release-info" => invocation.info = Some(crate::release::Info::Notes),
                "--generate-full-command-json-input" => invocation.template = Some(String::new()),
                "--help" | "-h" | "-?" => invocation.help = true,
                _ => invocation.global.push(arg),
            }
        } else if arg.starts_with("-v") && arg[2..].chars().all(|c| matches!(c, 'v' | 'h' | '?')) {
            invocation.version = true;
        } else if arg != "--" {
            invocation.rest.push(arg);
        }
    }
    Ok(invocation)
}
