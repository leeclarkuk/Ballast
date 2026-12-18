//! Terminal presentation shared by the commands.

use std::io::IsTerminal;

use crate::Ctx;

/// Wraps text in an ANSI style when `on`.
pub fn style(on: bool, code: &str, text: &str) -> String {
    if on {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Prints an error, and how to correct it, to stderr.
pub fn print_error(ctx: &Ctx, e: &ballast_core::Error) {
    let on = ctx.color && std::io::stderr().is_terminal();
    eprintln!("{} {e}", style(on, "1;31", "error:"));
    if let Some(h) = e.hint() {
        eprintln!("  {} {h}", style(on, "2", "hint:"));
    }
}
