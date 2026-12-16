//! hearth-mcp: sign in to a connector once, then let every agent use it.
//!
//!   hearth-mcp check <server-url>        can Hearth sign in here? (no sign-in)
//!   hearth-mcp login <id> <server-url>   sign in through the browser
//!   hearth-mcp status <id>               print the sign-in state as JSON
//!   hearth-mcp logout <id>               forget the sign-in
//!   hearth-mcp serve <id>                what agents run: MCP over stdio
//!   hearth-mcp context                   your personal context, over MCP stdio

mod context;
mod oauth;
mod proxy;
mod store;

use serde_json::json;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let (Some("check"), Some(url)) = (args.first().map(String::as_str), args.get(1)) {
        return match oauth::check(url) {
            Ok(v) => {
                println!("{v}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                println!("{}", json!({"ok": false, "error": e}));
                ExitCode::FAILURE
            }
        };
    }
    if args.first().map(String::as_str) == Some("context") {
        return match context::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let id = args.get(1).map(String::as_str).unwrap_or("");
    if !args.is_empty() && args[0] != "help" && !store::valid_id(id) {
        eprintln!("Connector ids use letters, digits, - and _ only.");
        return ExitCode::from(2);
    }
    let result = match (args.first().map(String::as_str), args.get(2)) {
        (Some("login"), Some(url)) => {
            oauth::login(id, url).map(|()| println!("{}", json!({"ok": true})))
        }
        (Some("status"), _) => status(id),
        (Some("logout"), _) => store::delete(id).map(|()| println!("{}", json!({"ok": true}))),
        (Some("serve"), _) => proxy::serve(id),
        _ => {
            eprintln!(
                "Usage: hearth-mcp login <id> <url> | status <id> | logout <id> | serve <id> | context"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn status(id: &str) -> Result<(), String> {
    let cred = store::load(id)?;
    println!(
        "{}",
        json!({
            "ok": true,
            "signedIn": cred.is_some(),
            "server": cred.as_ref().map(|c| c.server_url.clone()),
            "expiresAt": cred.as_ref().and_then(|c| c.expires_at),
            "canRenew": cred.as_ref().map(|c| c.refresh_token.is_some()),
        })
    );
    Ok(())
}
