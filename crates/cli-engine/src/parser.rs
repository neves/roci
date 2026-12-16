// Global options may be interleaved with service and group names. Scan them
// first, preserving their values and order, before resolving the command.
/// Release-information request selected by a global flag; the executable
/// owns presenting it.
#[derive(Clone, Copy)]
pub enum Info {
    Latest,
    Notes,
}

#[derive(Default)]
pub struct Invocation {
    pub version: bool,
    pub prompt: bool,
    pub info: Option<Info>,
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
        let flag_type = include_str!("../../../data/global-options.txt")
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
                "--cli-auto-prompt" | "-i" => invocation.prompt = true,
                "--latest-version" => invocation.info = Some(Info::Latest),
                "--release-info" => invocation.info = Some(Info::Notes),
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

// Parse a single line directly. Never pass interactive input to a shell.
impl Invocation {
    pub fn prompt_once(&mut self) -> Result<(), std::process::ExitCode> {
        use std::process::ExitCode;
        eprint!("oci> ");
        let mut line = String::new();
        if !matches!(std::io::stdin().read_line(&mut line),Ok(n) if n>0) || line.contains('\u{3}') {
            return Err(ExitCode::SUCCESS);
        }
        let Some(words) = shlex::split(&line) else {
            eprintln!("Error: invalid quoting");
            return Err(ExitCode::from(2));
        };
        let entered = match scan(words.into_iter()) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{error}");
                return Err(ExitCode::from(2));
            }
        };
        if entered.profile.is_some() {
            println!("--profile param should be provided before entering into interactive mode");
            return Err(ExitCode::SUCCESS);
        }
        self.version |= entered.version;
        self.help |= entered.help;
        self.info = entered.info.or(self.info.take());
        self.template = entered.template.or(self.template.take());
        self.rc_file = entered.rc_file.or(self.rc_file.take());
        self.rest.extend(entered.rest);
        self.global.extend(entered.global);
        Ok(())
    }
}
