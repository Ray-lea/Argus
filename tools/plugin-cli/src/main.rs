//! Language plugins from the command line, for those who write them and for
//! the checks of a repository of plugins. The rules are Argus's own
//! (`argus_app::plugins`), so what passes here is what Argus shows. Nothing
//! goes to the network. Guide: `docs/development/plugins.md`.
use argus_app::plugins::{self, EXTENSION, PluginFailure};
use argus_plugin::{LanguageTag, PluginError};
use argus_view_logic::plugins::BuiltIn;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Makes, checks and updates Argus language plugins.

usage: argus-plugin <command>

  new <tag>.argusplugin       writes a plugin with every text still to translate;
                              its language is the file's name, such as nl-NL
  check <file>...             lists what Argus would not show, what to look at again,
                              what has changed and what is missing; fails when a
                              file or a text is refused
  sync [--accept] <file>...   brings the file up to this version's texts; --accept
                              marks every translation as fitting today's English
  stats <file>...             one line for each file

exit code: 0 all well, 1 a file or a text is refused, 2 wrong use
";

/// The version whose texts these are.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    argus_view_logic::catalog::register();
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut out = String::new();
    let code = run(&args, &mut out);
    // A closed pipe is not a failure of the check.
    let _ = std::io::stdout().write_all(out.as_bytes());
    ExitCode::from(code)
}

/// What a command says of a file and whether all is well with it, or why it
/// could not be done.
type Done = Result<(String, bool), String>;

/// Runs a command, adding what it says to `out`; the exit code.
fn run(args: &[String], out: &mut String) -> u8 {
    let (command, mut rest) = match args.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("", args),
    };
    let accept = command == "sync" && rest.first().is_some_and(|arg| arg == "--accept");
    if accept {
        rest = &rest[1..];
    }
    let work: fn(&Path, bool) -> Done = match command {
        "new" if rest.len() == 1 => new,
        "check" => check,
        "sync" => sync,
        "stats" => stats,
        "help" | "--help" | "-h" => {
            out.push_str(USAGE);
            return 0;
        }
        _ => {
            out.push_str(USAGE);
            return 2;
        }
    };
    if rest.is_empty() || rest.iter().any(|arg| arg.starts_with('-')) {
        out.push_str(USAGE);
        return 2;
    }
    let mut code = 0;
    for file in rest {
        let (text, well) = match work(Path::new(file), accept) {
            Ok(done) => done,
            Err(error) => (format!("error: {error}\n"), false),
        };
        out.push_str(&plain(file));
        out.push('\n');
        for line in text.lines() {
            out.push_str("  ");
            out.push_str(&plain(line));
            out.push('\n');
        }
        if !well {
            code = 1;
        }
    }
    code
}

/// `text` with whatever a terminal might act on, or a reader not see, spelt
/// out: a plugin's name must not be able to rewrite what is said of it.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || argus_plugin::is_hidden(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

fn told(failure: &PluginFailure) -> String {
    match failure {
        PluginFailure::Invalid(error) => match error {
            PluginError::TooLarge => "the file is larger than 1 MiB".into(),
            PluginError::NotUtf8 => "the file is not UTF-8".into(),
            PluginError::ByteOrderMark => "the file starts with a byte order mark".into(),
            PluginError::Malformed { line, column } => {
                format!("not the JSON of a plugin, at line {line}, column {column}")
            }
            PluginError::UnknownFormat => "made for a newer version of Argus".into(),
            PluginError::UnknownKind => "not a language plugin".into(),
            PluginError::Field(field) => format!("{} breaks its rule", field.name()),
            PluginError::TooManyTexts => {
                format!("more than {} texts", argus_plugin::MAX_TEXTS)
            }
            PluginError::DuplicateKey => "a key appears twice".into(),
        },
        PluginFailure::Io(error) => error.to_string(),
        other => other.code(),
    }
}

fn new(path: &Path, _: bool) -> Done {
    let named = path.extension().is_some_and(|ext| ext == EXTENSION);
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    let tag = stem.filter(|_| named).and_then(LanguageTag::parse);
    let tag = tag.ok_or("name the file after its language, such as nl-NL.argusplugin")?;
    if path.symlink_metadata().is_ok() {
        return Err("there is a file of that name already".into());
    }
    let text = plugins::template(&tag, VERSION, BuiltIn::get());
    plugins::write_file(path, &text).map_err(|failure| told(&failure))?;
    Ok(("written\n".into(), true))
}

fn check(path: &Path, _: bool) -> Done {
    let read = plugins::read_file(path, BuiltIn::get()).map_err(|failure| told(&failure))?;
    let report = &read.plugin.report;
    Ok((report.to_string(), report.refused.is_empty()))
}

fn sync(path: &Path, accept: bool) -> Done {
    let read = plugins::read_file(path, BuiltIn::get()).map_err(|failure| told(&failure))?;
    let text = read
        .updated(VERSION, BuiltIn::get(), accept)
        .map_err(|failure| told(&failure))?;
    plugins::write_file(path, &text).map_err(|failure| told(&failure))?;
    check(path, false)
}

fn stats(path: &Path, _: bool) -> Done {
    let read = plugins::read_file(path, BuiltIn::get()).map_err(|failure| told(&failure))?;
    let summary = read.plugin.summary();
    let manifest = &summary.manifest;
    let line = format!(
        "{} {} ({}): {}% translated, {} refused, {} to check, {} stale\n",
        manifest.id,
        manifest.version,
        manifest.tag.as_str(),
        summary.coverage.percent(),
        summary.refused,
        summary.noted,
        summary.stale
    );
    Ok((line, summary.refused == 0))
}

#[cfg(test)]
mod tests;
