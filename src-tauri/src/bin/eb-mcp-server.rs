//! `eb-mcp-server`: EB MCP without windows, configured from the environment (see `server.rs` in eb-mcp-core).
//!
//! Without arguments it serves. `--version` prints the version and stops. Anything else is refused, so a
//! command this version does not have never starts a server by accident.

/// What the program was asked to do, from its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Serve,
    Version,
    Unknown(String),
}

fn asked(mut args: impl Iterator<Item = String>) -> Asked {
    match args.next() {
        None => Asked::Serve,
        Some(first) => match (first.as_str(), args.next()) {
            ("--version" | "-V", None) => Asked::Version,
            _ => Asked::Unknown(first),
        },
    }
}

#[tokio::main]
async fn main() {
    match asked(std::env::args().skip(1)) {
        Asked::Serve => {}
        Asked::Version => {
            println!("eb-mcp-server {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Asked::Unknown(argument) => {
            eprintln!(
                "eb-mcp-server kent {argument:?} niet. Zonder argumenten start de server; --version toont de versie."
            );
            std::process::exit(64);
        }
    }
    let _ = log::set_logger(&eb_mcp_core::server::StderrLog);
    log::set_max_level(log::LevelFilter::Info);
    let (config, accounts) = match eb_mcp_core::server::Config::from_env() {
        Ok(found) => found,
        Err(e) => {
            log::error!("{e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = eb_mcp_core::server::run(config, accounts).await {
        log::error!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Asked {
        asked(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn serves_without_arguments_and_refuses_what_it_does_not_know() {
        assert_eq!(of(&[]), Asked::Serve);
        assert_eq!(of(&["--version"]), Asked::Version);
        assert_eq!(of(&["-V"]), Asked::Version);
        assert_eq!(of(&["service", "on"]), Asked::Unknown("service".into()));
        assert_eq!(of(&["--version", "x"]), Asked::Unknown("--version".into()));
    }
}
