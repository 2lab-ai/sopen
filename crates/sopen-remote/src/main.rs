//! `sopen` on B in a `sopen B` session (`.prd/16-sopen-ssh.md` §4); the work is in the library.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = sopen_remote::Context::from_env();
    ExitCode::from(sopen_remote::run(&args, &ctx))
}
