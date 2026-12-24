//! The settings file of `eb-mcp-server`: the environment the server is set up from (server.rs), kept in a
//! file the user manages, for a server that a service manager starts and that has no shell to set it in.
//!
//! One `NAME=value` per line, as the `env_file` of a Docker Compose service has it, so the file of a container
//! setup is read as it is. Empty lines and lines that start with `#` are skipped, `export ` in front of a name
//! is allowed, and a value between one pair of single or double quotes loses the quotes. Nothing else is
//! interpreted: no variables, no escapes, no comment after a value.
//!
//! A line that cannot be read is named by its number only. Its text may hold a password or the token.

use std::collections::BTreeMap;
use std::path::Path;

/// The settings in `text`, by name. A name given twice keeps its last value.
pub fn parse(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut settings = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let (name, value) = line
            .split_once('=')
            .ok_or_else(|| format!("regel {} is geen NAAM=waarde", index + 1))?;
        let name = name.trim_end();
        if !is_name(name) {
            return Err(format!(
                "regel {} begint niet met de naam van een instelling",
                index + 1
            ));
        }
        settings.insert(name.to_owned(), unquoted(value.trim()).to_owned());
    }
    Ok(settings)
}

/// The settings in the file at `path`.
pub fn read(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{} is niet te lezen: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether others than the file's owner can read `path`. It holds the token, and perhaps passwords.
#[cfg(unix)]
pub fn readable_by_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o077 != 0)
}

/// Whether root looks at a folder of somebody else.
#[cfg(unix)]
pub fn of_another(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: it has no conditions and cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    root && std::fs::metadata(folder).is_ok_and(|is| is.uid() != 0)
}

#[cfg(not(unix))]
pub fn of_another(_folder: &Path) -> bool {
    false
}

/// Whether others than the file's owner can read `path`. Not known on this system: the folder's own
/// protection decides.
#[cfg(not(unix))]
pub fn readable_by_others(_path: &Path) -> bool {
    false
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn unquoted(value: &str) -> &str {
    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_and_values_as_a_compose_env_file_has_them() {
        let settings = parse(
            "# the gateway's settings\n\nEB_MCP_TOKEN=abc=def\n  EB_MCP_LISTEN = 127.0.0.1:47821  \r\nexport EB_MCP_DATA=\"/Users/me/.eb-mcp/data\"\nEB_MCP_FILES='/tmp/a b'\nEB_MCP_HOSTS=\nEB_MCP_TOKEN=last\n",
        )
        .unwrap();
        assert_eq!(settings["EB_MCP_TOKEN"], "last");
        assert_eq!(settings["EB_MCP_LISTEN"], "127.0.0.1:47821");
        assert_eq!(settings["EB_MCP_DATA"], "/Users/me/.eb-mcp/data");
        assert_eq!(settings["EB_MCP_FILES"], "/tmp/a b");
        assert_eq!(settings["EB_MCP_HOSTS"], "");
        assert_eq!(settings.len(), 5);
    }

    #[test]
    fn keeps_what_is_inside_a_value_as_it_is() {
        let settings = parse("A=\"half\nB=p@ss #1 \"x\"\nC='\n").unwrap();
        assert_eq!(settings["A"], "\"half");
        assert_eq!(settings["B"], "p@ss #1 \"x\"");
        assert_eq!(settings["C"], "'");
    }

    /// The line itself may hold a secret: only its number is said.
    #[test]
    fn names_a_bad_line_by_its_number_only() {
        let error = parse("A=1\ngeheim-zonder-is\n").unwrap_err();
        assert_eq!(error, "regel 2 is geen NAAM=waarde");
        let error = parse("1A=geheim\n").unwrap_err();
        assert!(error.starts_with("regel 1 "), "{error}");
        assert!(!error.contains("geheim"), "{error}");
    }

    #[test]
    fn says_which_file_cannot_be_read() {
        let missing = std::env::temp_dir().join(format!("eb-mcp-env-{}", uuid::Uuid::new_v4()));
        let error = read(&missing).unwrap_err();
        assert!(error.contains(&missing.display().to_string()), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn sees_a_file_others_can_read() {
        use std::os::unix::fs::PermissionsExt;
        let file = std::env::temp_dir().join(format!("eb-mcp-env-{}", uuid::Uuid::new_v4()));
        std::fs::write(&file, "A=1\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!readable_by_others(&file));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(readable_by_others(&file));
        std::fs::remove_file(&file).unwrap();
    }
}
