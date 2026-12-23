//! `sopen` CLI. Where it opens per spec §4a, routing per spec §3; every error is one line on
//! stderr and a non-zero exit (1 = error, 3 = a write refused because the remote changed). A run
//! forwarded to another machine leaves with that machine's exit code.

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use origin_proto::client::discover::{self, Found};
use origin_proto::client::{self, open};
use sopen::cache::{self, Dirs, Fetched};
use sopen::cut::{self, CutRequest};
use sopen::ffmpeg::{self, Rect};
use sopen::forward::Choice;
use sopen::gui;
use sopen::human;
use sopen::kind::{self, Kind};
use sopen::remote::{self, LocalFs, RemoteFs, SftpRemote, Stat, WriteOutcome};
use sopen::stems;
use sopen::target::{self, RemoteSpec, Target};
use sopen::usage::Record;
use sopen::{app, config, forward, raise, zed};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const EXIT_ERROR: u8 = 1;
const EXIT_CONFLICT: u8 = 3;

#[derive(Parser)]
#[command(
    name = "sopen",
    version = sopen::version_text(),
    long_version = sopen::long_version_text(),
    after_long_help = sopen::credits(),
    about = "Open a file or folder on another machine as if it were local",
    long_about = "Open a file or folder on another machine as if it were local.\n\n\
        SOURCE uses scp syntax: [user@]host:path (relative paths are under the remote home) or a \
        local path. A folder opens in xtools, sopen's own tool, in its file browser (two panels; \
        Enter shows a file in its viewer, F4 edits a text file in xtools's editor, Shift+F4 \
        opens VS Code or Zed). Text, when sopen's input and output are both a terminal, opens in \
        xtools's editor — in a window, or with no display in the terminal — and sopen ends when \
        the editor closes, so EDITOR=sopen works; a text above 256 MiB opens in its viewer \
        instead, and a text file that does not exist yet on the machine sopen runs on (its \
        folder does; HOST:path given to --target HOST is HOST's own) opens empty, created at its \
        first Save — never over SFTP. With input or \
        output not a terminal (a pipe, a launcher) text opens in VS Code \
        when present, otherwise Zed. Images, video and audio open in an xtools window. Any other \
        file (a \
        zip, a binary) asks first: open it in the xtools hex editor (the default) or save it to a \
        path you choose. --hex opens any file in \
        the hex editor. An http:// or https:// address opens in an xtools window (--browser: the \
        default browser).\n\n\
        It opens on this machine, or with --target HOST on HOST's screen (sopen runs there, \
        started over ssh). SOPEN_TARGET or `sopen config target HOST` make a HOST the default; \
        --here opens on this machine anyway. A loopback address (localhost, 127.0.0.1, [::1]) \
        opens on HOST through an ssh tunnel from this machine that closes when sopen ends \
        (Ctrl-C) or its window there is closed.\n\n\
        `sopen ssh B [COMMAND…]` — or `sopen B`, when B is a Host alias in ~/.ssh/config and \
        nothing is at ./B — logs in to B as `ssh B` does, on sopen's own ssh master; inside \
        that session `sopen FILE` on B opens FILE on this machine and waits for its window, \
        and `sopen http://127.0.0.1:PORT/` shows the page B serves there, through the session. \
        B needs no sopen: the first session puts a small client under \
        ~/.local/share/sopen/remote there; a sopen installed on B follows the session too \
        (--here keeps a run on B), and --target origin reaches it from a shell started \
        before it.\n\n\
        `sopen channel` shows the release channel (stable or preview) and `sopen channel \
        stable|preview` switches it; `sopen update` updates sopen on its channel — both \
        through Homebrew. A file named like a command (cut, stems, config, channel, update, \
        ssh) is given as ./NAME.",
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// [user@]host:path, a local path, or an http(s):// address
    #[arg(
        value_name = "SOURCE",
        required_unless_present_any = ["selftest_audio", "raise_window", "fkeys_watchdog", "address"]
    )]
    source: Option<String>,
    /// Open on HOST's screen instead of this machine's (sopen runs on HOST, over ssh); origin:
    /// the machine of the `sopen ssh` session this machine is in
    #[arg(long, value_name = "HOST", conflicts_with = "here")]
    target: Option<String>,
    /// Open on this machine, whatever a `sopen ssh` session, SOPEN_TARGET or the config say
    #[arg(long)]
    here: bool,
    /// Open a copy in this local app; Enter in the terminal uploads the changes
    #[arg(long, value_name = "APP")]
    app: Option<String>,
    /// Open the file in the xtools hex editor, whatever its type (no dialog first)
    #[arg(long, conflicts_with = "app")]
    hex: bool,
    /// Run xtools in this terminal: a folder in its file browser, a file in its folder with
    /// its viewer open — a text of at most 256 MiB in xtools's editor, ending when it closes.
    /// F12 (Alt+G) moves it into a window and back.
    #[arg(
        long,
        conflicts_with_all = ["app", "hex", "browser", "hold_until_eof", "selftest_audio", "raise_window", "fkeys_watchdog"]
    )]
    tui: bool,
    /// Open in a window on the machine it opens on (this one, or the target's screen); with no
    /// display here, an error
    #[arg(
        long,
        conflicts_with_all = ["app", "tui", "selftest_audio", "raise_window", "fkeys_watchdog"]
    )]
    gui: bool,
    /// Open the http(s):// address in the default browser of the machine it opens on
    // Refused beside the modes that open no address (they would ignore it); with a file SOURCE,
    // a usage error past clap (run_source).
    #[arg(long, conflicts_with_all = ["selftest_audio", "raise_window", "fkeys_watchdog"])]
    browser: bool,
    /// Internal (HOST's half of `sopen URL` through a tunnel, spec §4a): once the address is
    /// open, wait for the input's end — the other machine's sopen ending — then exit 0.
    #[arg(long, hide = true, requires = "here", conflicts_with_all = ["app", "hex"])]
    hold_until_eof: bool,
    /// Internal (HOST's half of the switch from `sopen --tui`, 10 §7.3): the switch's state is
    /// the first line of the input; the folder opens at it in a window that hands it back.
    #[arg(
        long,
        hide = true,
        requires_all = ["here", "gui"],
        conflicts_with_all = ["tui", "app", "hex", "hold_until_eof", "browser"]
    )]
    state_stdin: bool,
    /// Receipt check: play FILE on the real audio device at gain 0 for ~2 s and print the
    /// callback / underrun counts (AGENTS.md "Receipts").
    #[arg(
        long,
        hide = true,
        value_name = "FILE",
        conflicts_with_all = ["source", "app", "hex", "target", "here"]
    )]
    selftest_audio: Option<PathBuf>,
    /// Internal: bring the window of the editor just opened to the user on KDE Plasma (the
    /// detached child sopen starts after the hand-off; spec §3).
    #[arg(
        long,
        hide = true,
        value_name = "EDITOR",
        value_parser = ["code", "zed"],
        conflicts_with_all = ["source", "app", "hex", "target", "here", "selftest_audio"]
    )]
    raise_window: Option<String>,
    /// Internal: the opened folder's or file's name, which the editor window shows (with
    /// --raise-window).
    #[arg(
        long,
        hide = true,
        value_name = "NAME",
        requires = "raise_window",
        allow_hyphen_values = true
    )]
    raise_caption: Option<String>,
    /// Internal: the F-key switch's watchdog (`.prd/04-file-keys.md` §6.3), the child the first
    /// acquisition starts: once its input ends it releases the switch for HOLDER (`<pid>:<start>`).
    #[arg(
        long,
        hide = true,
        value_name = "HOLDER",
        requires = "fkeys_dir",
        conflicts_with_all = ["source", "app", "hex", "target", "here", "selftest_audio", "raise_window"]
    )]
    fkeys_watchdog: Option<String>,
    /// Internal (`sopen B`'s child on this machine, `.prd/16-sopen-ssh.md` §6): B's file, opened
    /// for B's session — through that session's ssh master only, in sopen's own windows.
    #[arg(
        long,
        hide = true,
        value_name = "B",
        requires = "here",
        conflicts_with_all = ["app", "tui", "target", "browser", "hold_until_eof", "state_stdin", "selftest_audio", "raise_window", "fkeys_watchdog"]
    )]
    from_origin: Option<String>,
    /// Internal (`sopen B`'s child for an address on B's loopback, `.prd/16-sopen-ssh.md`
    /// §6.1): with --from-origin and no SOURCE, the address in SOPEN_ORIGIN_ADDRESS is shown in
    /// sopen's address window through a tunnel over the session's master, held to the tunnel.
    #[arg(
        long,
        hide = true,
        requires = "from_origin",
        conflicts_with_all = ["source", "hex", "gui"]
    )]
    address: bool,
    /// Internal: the holder's state folder (with --fkeys-watchdog).
    #[arg(
        long,
        hide = true,
        value_name = "DIR",
        requires = "fkeys_watchdog",
        conflicts_with_all = ["source", "app", "hex", "target", "here", "selftest_audio", "raise_window"]
    )]
    fkeys_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Cut IN..OUT of an audio/video file into a new file next to it (never overwrites)
    Cut {
        /// [user@]host:path, or a local path
        #[arg(value_name = "SOURCE")]
        target: String,
        /// Start: SS, MM:SS or HH:MM:SS(.ms)
        #[arg(value_name = "IN")]
        start: String,
        /// End: SS, MM:SS or HH:MM:SS(.ms)
        #[arg(value_name = "OUT")]
        end: String,
        /// Crop the video to this rectangle in source pixels
        #[arg(long, value_name = "X,Y,W,H")]
        crop: Option<String>,
    },
    /// Split the audio into voice and music: two new files next to it (never overwrites)
    Stems {
        /// [user@]host:path, or a local path (audio or video)
        #[arg(value_name = "SOURCE")]
        target: String,
        /// The separation model (UVR-MDX-NET-Voc_FT.onnx) instead of SOPEN_STEMS_MODEL or the
        /// one installed with sopen
        #[arg(long, value_name = "PATH")]
        model: Option<PathBuf>,
        /// Internal (the window's child, spec §7a): encode into this folder, which the parent
        /// made (empty) and removes.
        #[arg(long, hide = true, value_name = "DIR", requires = "wait_to_publish")]
        work_dir: Option<PathBuf>,
        /// Internal (the window's child): once encoded, print the ready line and publish only
        /// when stdin says `publish`; stdin's end before that stops the child.
        #[arg(long, hide = true, requires = "work_dir")]
        wait_to_publish: bool,
    },
    /// Show the config file, or set where `sopen SOURCE` opens by default and what the Mac's
    /// top row sends while an xtools window is in front
    Config {
        #[command(subcommand)]
        key: Option<ConfigKey>,
    },
    /// Show the release channel this sopen is on (stable or preview), or switch to CHANNEL
    /// through Homebrew (a file named `channel` is `./channel`)
    Channel {
        /// stable or preview: install that channel's formula and remove the other one
        #[arg(value_name = "CHANNEL", value_parser = ["stable", "preview"])]
        channel: Option<String>,
    },
    /// Update sopen through Homebrew on its channel (a file named `update` is `./update`)
    Update,
    /// Log in to B as `ssh B` does; in that session `sopen FILE` on B opens FILE here (a file
    /// named `ssh` is `./ssh`)
    Ssh {
        /// [user@]host, as --target takes it: ports, users, jump hosts and other options live in
        /// ~/.ssh/config under the alias
        #[arg(value_name = "B", allow_hyphen_values = true)]
        host: String,
        /// Run this on B instead of its login shell, as `ssh B COMMAND` does
        #[arg(
            value_name = "COMMAND",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ConfigKey {
    /// Open on HOST by default (--here and --target still decide one run)
    Target {
        /// [user@]host, as --target takes it
        #[arg(value_name = "HOST", required_unless_present = "unset")]
        host: Option<String>,
        /// Open on this machine by default again
        #[arg(long, conflicts_with = "host")]
        unset: bool,
    },
    /// macOS: F1…F12 without fn while an xtools window is in front (function, the default), or
    /// the system's setting, never touched (system)
    Fkeys {
        #[arg(value_name = "MODE", value_parser = ["function", "system"])]
        mode: String,
    },
}

/// A command line sopen cannot run, found past clap (an address with `--app`): exit 2, as
/// clap's own usage errors.
#[derive(Debug)]
struct Usage(String);

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

const EXIT_USAGE: u8 = 2;

/// A write that was refused because the remote changed since the fetch (exit 3).
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn main() -> ExitCode {
    // The app's marker and the embedded clients stay in the binary (`remote_clients`).
    sopen::remote_clients::keep_in_binary();
    // `--state-stdin`: its relayed output is passed on to the session to the last byte when
    // `main` ends, a panic's message included (a no-op for any other run).
    let _relayed = gui::switch_host::EndOfRun;
    // `sopen B` (16 §2): one argument naming a Host alias, nothing at `./B` — the login.
    if let Some(alias) = login_alias() {
        return exit(cache::dirs().and_then(|dirs| sopen::origin::login::run(&alias, None, &dirs)));
    }
    let cli = Cli::parse();
    if let Some(editor) = cli
        .raise_window
        .as_deref()
        .and_then(raise::Editor::from_arg)
    {
        raise::window_now(editor, cli.raise_caption.as_deref().unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    if let (Some(holder), Some(dir)) = (&cli.fkeys_watchdog, &cli.fkeys_dir) {
        return ExitCode::from(sopen::fnkeys::watchdog_main(holder, dir));
    }
    if let Some(file) = &cli.selftest_audio {
        return match gui::playback::selftest(file) {
            Ok(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("sopen: {}", format!("{e:#}").replace('\n', " "));
                ExitCode::from(EXIT_ERROR)
            }
        };
    }
    let mut rec = Record::default();
    let dirs = cache::dirs();
    let with_dirs = || dirs.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"));
    let result = match cli.cmd {
        // Not a run on a file: no usage line.
        Some(Cmd::Config { key }) => return exit(run_config(key).map(|()| 0)),
        Some(Cmd::Channel { channel }) => return exit(run_channel(channel.as_deref()).map(|()| 0)),
        Some(Cmd::Update) => return exit(run_update().map(|()| 0)),
        Some(Cmd::Ssh { host, command }) => return exit(run_ssh(&host, command)),
        Some(Cmd::Cut {
            target,
            start,
            end,
            crop,
        }) => with_dirs().and_then(|dirs| {
            run_cut(&target, &start, &end, crop.as_deref(), dirs, &mut rec).map(|()| 0)
        }),
        Some(Cmd::Stems {
            target,
            model,
            work_dir,
            wait_to_publish,
        }) => with_dirs().and_then(|dirs| {
            let child = (work_dir.as_deref(), wait_to_publish);
            run_stems(&target, model.as_deref(), child, dirs, &mut rec).map(|()| 0)
        }),
        None => with_dirs().and_then(|dirs| {
            if let Some(dest) = &cli.from_origin {
                let source = cli.source.as_deref().unwrap_or_default();
                if cli.address {
                    return from_origin_address(dest, dirs);
                }
                from_origin(dest, source)?;
            }
            run_source(
                cli.source.as_deref().unwrap_or_default(),
                cli.target.as_deref(),
                cli.here,
                cli.hold_until_eof,
                cli.browser,
                cli.app.as_deref(),
                cli.hex,
                cli.tui,
                cli.gui,
                cli.state_stdin,
                dirs,
                &mut rec,
            )
        }),
    };
    rec.ok = matches!(result, Ok(0));
    // 06 §11: what every stream of the run received.
    rec.bytes_fetched = gui::streamed::bytes_fetched();
    if let Ok(dirs) = &dirs {
        if let Err(e) = sopen::usage::append(&dirs.state, &rec) {
            sopen::debug!("usage log not written: {e:#}");
        }
    }
    exit(result)
}

/// `sopen B`'s alias (16 §2, [`sopen::origin::route::login_alias`]): this command line, `HOME`'s
/// ssh config and the working folder.
fn login_alias() -> Option<String> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // The words sopen reads first stay its commands (16 §2: `./NAME` is the file, an alias of
    // that name is `sopen ssh NAME`).
    let commands = <Cli as clap::CommandFactory>::command();
    if args.first().and_then(|a| a.to_str()).is_some_and(|word| {
        word == "help" || commands.get_subcommands().any(|c| c.get_name() == word)
    }) {
        return None;
    }
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    let cwd = std::env::current_dir().ok()?;
    sopen::origin::route::login_alias(&args, home.as_deref(), &cwd)
}

/// The sentence a `sopen ssh` option is refused with (16 §2, as 01 §4a requires for HOST).
const SSH_OPTIONS: &str =
    "ports, users, jump hosts and other options live in ~/.ssh/config under the alias";

/// `sopen ssh B [COMMAND…]` (16 §2): the login, whatever B is.
fn run_ssh(host: &str, command: Vec<String>) -> Result<u8> {
    forward::check_host(host).map_err(|why| Usage(format!("ssh: {why} — {SSH_OPTIONS}")))?;
    let command = (!command.is_empty()).then(|| command.join(" "));
    let dirs = cache::dirs()?;
    sopen::origin::login::run(host, command, &dirs)
}

/// `--from-origin <B>` (16 §6): this run opens B's file for B's session — B's own path, by the
/// destination the handler gave, in a window (no display here: exit 1, never another route).
fn from_origin(dest: &str, source: &str) -> Result<()> {
    let control = std::env::var_os(sopen::origin::handler::CONTROL_ENV).map(PathBuf::from);
    sopen::origin::begin_from_origin(dest, control)?;
    let own = || {
        Usage(format!(
            "--from-origin {dest} opens {dest}'s own files ({dest}:/path)"
        ))
    };
    // An address is never B's file: for a B named `http`, `http://host/x` would be one, and the
    // run would load it here (review round 1).
    if sopen::url::parse(source).is_some() {
        bail!(own());
    }
    match target::parse(source) {
        Ok(Target::Remote(spec)) if spec.destination() == dest && spec.path.starts_with('/') => {}
        _ => bail!(own()),
    }
    window_here(gui::display_available())
}

/// `--from-origin <B> --address` (16 §6.1, owner message 40 item 9): this run shows an address
/// on B's loopback for B's session. SOURCE is read back by `origin_proto::address`'s rule — the
/// handler built it from a request it checked; this run checks it again and takes only that
/// form. Then a tunnel of its own on this machine's loopback, every connection relayed through
/// the session's master ([`sopen::origin::tunnel`]), and the address window on it, held to the
/// tunnel's origin; the window closed, the tunnel closes, exit 0. No display, or an engine that
/// does not hold such a page: exit 1, never another route (not the system browser).
fn from_origin_address(dest: &str, dirs: &Dirs) -> Result<u8> {
    use gui::web::address::{self, FromSession};
    use sopen::origin::tunnel::{Spec, Tunnel};
    let control = std::env::var_os(sopen::origin::handler::CONTROL_ENV).map(PathBuf::from);
    sopen::origin::begin_from_origin(dest, control)?;
    // The address is the first line of the input, the session's pipe — never the command line,
    // which `ps` shows every user (a `?token=`), nor the environment, which every process this
    // run starts would inherit. The pipe's end, later, is the session's (`sopen B` gone).
    let mut given = String::new();
    let mut first = std::io::Read::take(std::io::stdin().lock(), 4096);
    let _ = std::io::BufRead::read_line(&mut first, &mut given);
    drop(first);
    let given = given.strip_suffix('\n').unwrap_or_default();
    let address = match origin_proto::address::parse(given) {
        Some(Ok(address)) if address.url() == given => address,
        _ => bail!(Usage(format!(
            "--from-origin {dest} --address opens an address on {dest}'s own loopback, given on \
             the first line of its input (http://127.0.0.1:PORT/…)"
        ))),
    };
    let spec = Spec {
        ssh: "ssh".into(),
        connection: remote::connection_args(dest, &dirs.state)?,
        dest: dest.to_string(),
        target: address.forward_target(),
    };
    if tunnel_only() {
        return tunnel_alone(spec);
    }
    window_here(gui::display_available())?;
    address::held_here().map_err(|why| {
        anyhow::anyhow!("{why}: a page from {dest} opens only in sopen's own window")
    })?;
    let tunnel = Tunnel::open(spec).context("the tunnel")?;
    // The window hears the session's end before the relays end, and seals its view then.
    let session = address::SessionEnd::default();
    let woken = session.clone();
    tunnel.on_end(move || woken.end());
    tunnel.watch_session(std::io::stdin())?;
    let scheme = address.scheme.word();
    let view = format!("{scheme}://127.0.0.1:{}{}", tunnel.port(), address.path);
    let url = match sopen::url::parse(&view) {
        Some(Ok(url)) => url,
        _ => bail!("the tunnel's address does not read back"),
    };
    let from = FromSession {
        dest: dest.to_string(),
        shown: address.shown(),
        theirs: format!("{}:{}", address.host, address.port),
        said: Box::new(tunnel.teller()),
        ended: session.clone(),
    };
    sopen::debug!(
        "{} through the tunnel on port {}",
        address.shown(),
        tunnel.port()
    );
    let hooks = gui::Hooks::from_env()?;
    let ran = address::run_held(&url, from, &hooks);
    address::close_tunnel(tunnel);
    ran?;
    Ok(0)
}

/// The test hook `SOPEN_TEST_TUNNEL_ONLY=1`, read by a debug build only (the tests'; a release
/// build never does): the address child opens its tunnel and no window ([`tunnel_alone`]).
fn tunnel_only() -> bool {
    cfg!(debug_assertions) && std::env::var_os("SOPEN_TEST_TUNNEL_ONLY").is_some_and(|v| v == "1")
}

/// [`tunnel_only`]'s run: the tunnel opened, `sopen-test-tunnel <port>` on the standard output;
/// then each line of the input (the session's pipe, past the address) is a command: `said` asks
/// what the relays said last, answered `sopen-test-tunnel-said <line>` (or `none`); `close` is
/// the window's close — the tunnel closed, `sopen-test-tunnel-closed`, exit 0. The input's end is
/// the session's: the tunnel ends ([`sopen::origin::tunnel::Tunnel::end_session`]),
/// `sopen-test-tunnel-ended <what it said>` is printed, and the run stays, as the window would,
/// until it is killed.
fn tunnel_alone(spec: sopen::origin::tunnel::Spec) -> Result<u8> {
    let mut tunnel = sopen::origin::tunnel::Tunnel::open(spec).context("the tunnel")?;
    let mut out = std::io::stdout();
    sopen::url::write_cue(&mut out, &format!("sopen-test-tunnel {}", tunnel.port()));
    let said = |tunnel: &sopen::origin::tunnel::Tunnel| {
        tunnel.said().unwrap_or_else(|| "none".to_string())
    };
    loop {
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        match line.trim_end() {
            "close" => {
                tunnel.close();
                sopen::url::write_cue(&mut out, "sopen-test-tunnel-closed");
                return Ok(0);
            }
            _ => {
                let line = format!("sopen-test-tunnel-said {}", said(&tunnel));
                sopen::url::write_cue(&mut out, &line);
            }
        }
    }
    tunnel.end_session();
    let line = format!("sopen-test-tunnel-ended {}", said(&tunnel));
    sopen::url::write_cue(&mut out, &line);
    loop {
        std::thread::park();
    }
}

/// The exit code: a forwarded run's own, else 0, or 1 / 3 with the error on one stderr line —
/// or 128 + the signal (130, 143) when Ctrl-C or SIGTERM cancelled a save without a window.
fn exit(result: Result<u8>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            let line = format!("{e:#}").replace('\n', " ");
            let signalled = e.chain().find_map(|c| c.downcast_ref());
            if let Some(signalled) = signalled {
                // Not `eprintln!`, which panics on a write error: a terminal that hung up (the
                // TUI's SIGHUP) fails every write.
                let _ = writeln!(std::io::stderr(), "sopen: {line}");
                let signalled: &gui::term::Signalled = signalled;
                return ExitCode::from(signalled.exit_code());
            }
            eprintln!("sopen: {line}");
            let interrupted = e.chain().find_map(|c| c.downcast_ref());
            if let Some(interrupted) = interrupted {
                let interrupted: &gui::binary::Interrupted = interrupted;
                ExitCode::from(interrupted.exit_code())
            } else if e.chain().any(|c| c.is::<Refused>()) {
                ExitCode::from(EXIT_CONFLICT)
            } else if e.chain().any(|c| c.is::<Usage>()) {
                ExitCode::from(EXIT_USAGE)
            } else {
                ExitCode::from(EXIT_ERROR)
            }
        }
    }
}

/// `\r`-updated progress on stderr, only when stderr is a terminal.
struct Progress {
    label: String,
    tty: bool,
    shown: bool,
    last: Option<Instant>,
}

impl Progress {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            tty: std::io::stderr().is_terminal(),
            shown: false,
            last: None,
        }
    }

    fn show(&mut self, text: String, force: bool) {
        if !self.tty {
            return;
        }
        let due = self.last.is_none_or(|t| t.elapsed().as_millis() >= 100);
        if force || due {
            eprint!("\r\x1b[2K{} {text}", self.label);
            let _ = std::io::stderr().flush();
            self.shown = true;
            self.last = Some(Instant::now());
        }
    }

    fn bytes(&mut self, done: u64, total: u64) {
        let pct = (done * 100).checked_div(total).unwrap_or(100);
        self.show(
            format!("{pct:>3}% {} / {}", human(done), human(total)),
            done == total,
        );
    }

    fn fraction(&mut self, f: f64) {
        self.show(format!("{:>3}%", (f * 100.0).round() as u64), f >= 1.0);
    }

    fn finish(&mut self) {
        if self.shown {
            eprintln!();
            self.shown = false;
        }
    }
}

/// Where a target lives: the remote connection or the local disk, plus labels for output.
enum Place {
    Remote(RemoteSpec, Box<SftpRemote>),
    Local(LocalFs),
}

impl Place {
    fn connect(target: &Target, dirs: &Dirs, rec: &mut Record) -> Result<(Self, String)> {
        match target {
            Target::Remote(spec) => {
                rec.host = Some(spec.label());
                let fs = SftpRemote::connect(spec, &dirs.state).map_err(refusal_said)?;
                Ok((Place::Remote(spec.clone(), Box::new(fs)), spec.path.clone()))
            }
            Target::Local(path) => {
                let path = path
                    .to_str()
                    .context("local path is not valid UTF-8")?
                    .to_string();
                Ok((Place::Local(LocalFs::new()), path))
            }
        }
    }

    fn fs(&mut self) -> &mut dyn RemoteFs {
        match self {
            Place::Remote(_, fs) => fs.as_mut(),
            Place::Local(fs) => fs,
        }
    }

    /// How a path on this place is printed: `host:/abs` or the local path.
    fn display(&self, abs: &str) -> String {
        match self {
            Place::Remote(spec, _) => spec.display(abs),
            Place::Local(_) => abs.to_string(),
        }
    }

    fn host_label(&self) -> String {
        match self {
            Place::Remote(spec, _) => cache::host_key(Some(&spec.label())),
            Place::Local(_) => cache::LOCAL_HOST.to_string(),
        }
    }

    /// Hands the connection over: the file layer, how to reopen it if the session dies while
    /// a window is open, and the host label (`None` for local files).
    fn into_parts(
        self,
        dirs: &Dirs,
    ) -> (
        Box<dyn RemoteFs + Send>,
        Option<gui::Reconnect>,
        Option<String>,
    ) {
        match self {
            Place::Remote(spec, fs) => {
                let label = spec.label();
                let state = dirs.state.clone();
                let reconnect: gui::Reconnect = Box::new(move || {
                    let fs = SftpRemote::connect(&spec, &state)?;
                    Ok(Box::new(fs) as Box<dyn RemoteFs + Send>)
                });
                (fs, Some(reconnect), Some(label))
            }
            Place::Local(fs) => (Box::new(fs), None, None),
        }
    }

    /// Hands the connection to a window ([`Place::into_parts`]).
    fn into_origin(self, abs: &str, at: Stat, dirs: &Dirs) -> gui::Origin {
        let (fs, reconnect, label) = self.into_parts(dirs);
        gui::Origin::new(fs, reconnect, label, abs.to_string(), at)
    }
}

/// 06 §6: a session sshd refused at open is said in the window's words (nothing is open yet);
/// any other error is as it was.
fn refusal_said(e: anyhow::Error) -> anyhow::Error {
    if sopen::stream::session_refused(&format!("{e:#}")) {
        sopen::debug!("{e:#}");
        anyhow::anyhow!(sopen::stream::SESSION_REFUSED)
    } else {
        e
    }
}

/// Claims the cached copy of `abs` for this session, moves an earlier copy's unsaved edits
/// aside, fetches with a progress line, and records what the copy now holds; records size and
/// fetch time. Every fetch into the cache goes through here (or [`cache::fetch_claimed`], its
/// core), so no session replaces or moves a copy another one is editing.
fn fetch_to_cache(place: &mut Place, abs: &str, dirs: &Dirs, rec: &mut Record) -> Result<Fetched> {
    let (_, name) = remote::split_parent(abs);
    let mut progress = Progress::new(format!("fetching {name}"));
    let host = place.host_label();
    let fetched = cache::fetch_claimed(place.fs(), &host, abs, &dirs.cache, &mut |done, total| {
        progress.bytes(done, total)
    });
    progress.finish();
    let (fetched, ms) = fetched?;
    rec.fetch_ms = ms;
    rec.bytes = fetched.at.size;
    Ok(fetched)
}

/// `sopen config [target HOST | target --unset | fkeys function|system]`.
fn run_config(key: Option<ConfigKey>) -> Result<()> {
    let path = config::path()?;
    match key {
        None => {
            let current = config::load(&path)?;
            println!("{}", path.display());
            match current.target {
                Some(host) => println!("target = {host}"),
                None => println!("target is not set"),
            }
            if let Some(fkeys) = current.fkeys {
                println!("fkeys = {}", fkeys.word());
            }
            if let Some(host) = std::env::var("SOPEN_TARGET").ok().filter(|h| !h.is_empty()) {
                println!("SOPEN_TARGET={host} is set in this environment and comes first");
            }
        }
        Some(ConfigKey::Target { unset: true, .. }) => {
            config::unset_target(&path)?;
            println!("target is not set ({})", path.display());
        }
        Some(ConfigKey::Target { host, .. }) => {
            let host = host.context("give a HOST, or --unset")?;
            config::set_target(&path, &host)?;
            println!("target = {host} ({})", path.display());
        }
        Some(ConfigKey::Fkeys { mode }) => {
            let fkeys = match mode.as_str() {
                "system" => config::Fkeys::System,
                _ => config::Fkeys::Function,
            };
            config::set_fkeys(&path, fkeys)?;
            println!("fkeys = {} ({})", fkeys.word(), path.display());
        }
    }
    Ok(())
}

/// `sopen channel [stable|preview]` (spec §4b): the channel, or a switch through brew.
fn run_channel(word: Option<&str>) -> Result<()> {
    use sopen::channel::{self, Channel, RealHost};
    let host = RealHost::new();
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    match word.and_then(Channel::from_word) {
        Some(target) => channel::switch(&host, target, &mut out, &mut err),
        None => channel::show(&host, &mut out, &mut err),
    }
}

/// `sopen update` (spec §4b): brew upgrades this sopen on its channel.
fn run_update() -> Result<()> {
    let host = sopen::channel::RealHost::new();
    sopen::channel::update(&host, &mut std::io::stdout(), &mut std::io::stderr())
}

/// `sopen SOURCE`: on this machine, or forwarded to the target HOST (spec §4a). Returns the exit
/// code — HOST's own when forwarded.
#[allow(clippy::too_many_arguments)]
fn run_source(
    source: &str,
    flag: Option<&str>,
    here: bool,
    hold: bool,
    browser: bool,
    app_name: Option<&str>,
    hex: bool,
    tui: bool,
    gui: bool,
    state_stdin: bool,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<u8> {
    // HOST's half of the switch: a folder here, whatever the destination (it is told `--here`).
    if state_stdin {
        return run_state_stdin(source, dirs, rec).map(|()| 0);
    }
    // A `--from-origin` run's source is the session's B's own (`from_origin` checked it).
    if sopen::origin::from_origin().is_none() {
        refuse_origin_source(source)?;
    }
    // An address before anything reads SOURCE as a path or `host:path` (`http` would be a host).
    if let Some(url) = sopen::url::parse(source) {
        if tui {
            return Err(Usage(format!(
                "--tui opens a folder or a file; {} is an address",
                sopen::url::redacted(source)
            ))
            .into());
        }
        return run_url(
            source, url, flag, here, hold, browser, app_name, hex, gui, dirs, rec,
        );
    }
    // The terminal is here whatever the destination: the destination is where the switch opens
    // the window, read when the owner switches (10 §7.1, §11 row 3).
    if tui {
        return run_tui(source, flag, here, dirs, rec).map(|()| 0);
    }
    for (given, flag_name) in [(hold, forward::HOLD_FLAG), (browser, forward::BROWSER_FLAG)] {
        if given {
            return Err(Usage(format!(
                "{flag_name} is for an http(s):// address, not a file"
            ))
            .into());
        }
    }
    let chosen = forward::choose(here, flag, this_session, forward::target_env, config_target)?;
    let hostname = forward::hostname();
    let flags = origin_proto::Flags { hex, gui };
    let host = match chosen {
        Choice::Session(found) => {
            return to_session(Some(found), source, app_name, flags, false, rec)
        }
        Choice::Origin => return to_session(None, source, app_name, flags, false, rec),
        Choice::Host(host) if !forward::is_here(&host, hostname.as_deref()) => host,
        Choice::Here | Choice::Host(_) => {
            if gui {
                window_here(gui::display_available())?;
            }
            return run_open(source, app_name, hex, (flag, here), dirs, rec).map(|()| 0);
        }
    };
    let there = forward::source_for(&host, source, hostname.as_deref(), |path| {
        LocalFs::new().realpath(path)
    })?;
    if let Ok(Target::Remote(spec)) = target::parse(source) {
        rec.host = Some(spec.label());
    }
    rec.ext = kind::extension(remote::split_parent(&there).1);
    rec.action = Some("open");
    rec.target = Some(host.clone());
    sopen::debug!("opening {there} on {host}");
    let flags = forward::Flags {
        app: app_name,
        gui: forward_gui(gui, app_name.is_some(), || {
            auto_gui(hex, gui::Hooks::from_env().ok().as_ref(), || {
                seen_kind(source)
            })
        }),
        hex,
        browser: false,
    };
    let code = forward::run(&host, &there, flags, &dirs.state)?;
    // HOST refused a write because the file changed (spec §5): a conflict here too (§10).
    rec.conflict = code == EXIT_CONFLICT;
    Ok(code)
}

/// `sopen URL` (spec §4a, 09 §7): opened here ([`open_url`]: an xtools window); with a HOST, on
/// HOST — a loopback address served from here through a tunnel that lives as long as this sopen
/// (or HOST's window), any other passed to HOST's sopen as it is. `browser` (`--browser`) is the
/// system browser, as before 09, and goes to HOST's sopen on both routes. `gui` (`--gui`) stays
/// here, never forwarded with an address (10 §11 row 4): here it asks for a display.
#[allow(clippy::too_many_arguments)]
fn run_url(
    source: &str,
    url: std::result::Result<sopen::url::Url, String>,
    flag: Option<&str>,
    here: bool,
    hold: bool,
    browser: bool,
    app_name: Option<&str>,
    hex: bool,
    gui: bool,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<u8> {
    for (given, flag_name) in [(app_name.is_some(), "--app"), (hex, "--hex")] {
        if given {
            return Err(Usage(address_not_a_file(flag_name, source, browser)).into());
        }
    }
    let url = url.map_err(|why| anyhow::anyhow!("not an address sopen can open: {why}"))?;
    rec.action = Some("open");
    let chosen = forward::choose(here, flag, this_session, forward::target_env, config_target)?;
    let hostname = forward::hostname();
    let host = match chosen {
        // The session carries an address on this machine's loopback (16 §4, owner message 40
        // item 9): A shows it in sopen's own window; any other is refused there.
        Choice::Session(found) => {
            let flags = origin_proto::Flags::default();
            return to_session(Some(found), source, None, flags, browser, rec);
        }
        Choice::Origin => {
            let flags = origin_proto::Flags::default();
            return to_session(None, source, None, flags, browser, rec);
        }
        Choice::Host(host) if !forward::is_here(&host, hostname.as_deref()) => host,
        Choice::Here | Choice::Host(_) => {
            if gui {
                window_here(gui::display_available())?;
            }
            return open_url(&url, hold, browser, dirs).map(|()| 0);
        }
    };
    rec.target = Some(host.clone());
    if url.is_loopback() {
        sopen::debug!("opening {} on {host} through a tunnel", url.shown());
        forward::tunnel(&host, &url, browser, &dirs.state)
    } else {
        sopen::debug!("opening {} on {host}", url.shown());
        let flags = forward::Flags {
            browser,
            ..forward::Flags::default()
        };
        forward::run(&host, url.as_str(), flags, &dirs.state)
    }
}

/// The config's `target` (01 §4a), read only when it decides.
fn config_target() -> Result<Option<String>> {
    Ok(config::load(&config::path()?)?.target)
}

/// The `sopen B` session this sopen runs in (16 §4, SS-real): `SOPEN_ORIGIN_SOCK`'s, when it
/// answers `hello`. Never a scan — so a sopen on B's own desktop is never pulled to A — and
/// nothing is asked without the variable. No socket there, or a refused connect, is a session
/// gone: `None`, B's own order goes on. A socket there that does not answer (in time, or in the
/// protocol) is an error, so the open goes nowhere else — not to B, not to another host — and
/// the socket is kept (16 §4: only a refused connect marks one dead).
fn this_session() -> Result<Option<Found>> {
    if std::env::var_os(origin_proto::session::SOCK_ENV).is_none_or(|sock| sock.is_empty()) {
        return Ok(None);
    }
    let ctx = client::Context::from_env();
    match discover::from_env(&ctx) {
        discover::EnvSession::Live(found) => Ok(Some(found)),
        discover::EnvSession::Unset | discover::EnvSession::Gone => Ok(None),
        discover::EnvSession::Silent => {
            let label = ctx.pick.as_deref().map(client::printable);
            bail!(origin_proto::session::not_answering(label.as_deref()))
        }
    }
}

/// SOURCE opened on A through the `sopen B` session (16 §4, SS-real) — the client's own steps,
/// `origin_proto::client`'s one copy: `found`, the session that answered, or (`origin` as the
/// target) `SOPEN_ORIGIN_SOCK`'s, else the scan's, with its tmux hint; then B's own path resolved,
/// one `open`, connected until A's `ended`, `opened on <label>` or the fixed sentence, A's code
/// the exit code. An address on this machine's own loopback (`origin_proto::address`, the one
/// copy of that rule) is one `address` instead — A shows it in sopen's address window through a
/// tunnel over the session — `opened <address> on <label>` for 0. What the protocol cannot carry
/// is refused as the client refuses it, `--here` named as the way to do it here (exit 2):
/// `--app`, `--browser`, another address, one with a user or password, `host:path`. So B makes
/// A do nothing but open B's own files, and show the pages B serves itself, in sopen's windows
/// (16 §7).
fn to_session(
    found: Option<Found>,
    source: &str,
    app_name: Option<&str>,
    flags: origin_proto::Flags,
    browser: bool,
    rec: &mut Record,
) -> Result<u8> {
    let found = match found {
        Some(found) => found,
        None => {
            let ctx = client::Context::from_env();
            let found = discover::discover(&ctx).map_err(|missing| anyhow::anyhow!("{missing}"))?;
            discover::hint(&ctx, &found);
            found
        }
    };
    rec.action = Some("open");
    rec.target = Some(origin_proto::session::ORIGIN.to_string());
    if app_name.is_some() {
        bail!(Usage(origin_proto::session::no_app_through(&found.label)));
    }
    // An address: on this machine's loopback, to A as one `address`; else refused (16 §4).
    if let Some(parsed) = origin_proto::address::parse(source) {
        if browser {
            bail!(Usage(origin_proto::session::no_browser_through(
                &found.label
            )));
        }
        let (line, shown) = open::address_request(parsed, &found.label)
            .map_err(|sentence| Usage(format!("{sentence} — {}", origin_proto::session::HERE)))?;
        return Ok(open::ask_address(&found, &line, &shown));
    }
    // `host:path`: not this machine's file (16 §4). By sopen's own reading of
    // SOURCE — what it would have opened here, it sends.
    let local = sopen::url::parse(source).is_none()
        && matches!(target::parse(source), Ok(Target::Local(_)));
    if !local {
        bail!(Usage(origin_proto::session::only_this_machine_here(
            &found.label
        )));
    }
    rec.ext = kind::extension(remote::split_parent(source).1);
    // A file that is not there yet, in a folder that is (16 §4): the session carries only B's
    // files that exist — the client's refusal, and `--here`, which makes a new one here (ED-new),
    // named only where `--here` would, by ED-new's own rule ([`new_text_run`]: a text name, no
    // `--hex`, this run's terminals and hooks; `--app` is refused above).
    let folder = Path::new(source)
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if let Err(e) = std::fs::symlink_metadata(source) {
        if e.kind() == std::io::ErrorKind::NotFound && folder.is_dir() {
            let shown = client::printable(source);
            let made_here = target::parse(source)
                .ok()
                .and_then(|target| new_text_run(&target, flags.hex))
                .is_some();
            if !made_here {
                bail!("{shown}: {e}");
            }
            bail!("{shown}: {e} — {}", origin_proto::session::NEW_FILE_HERE);
        }
    }
    let line = match open::request(&[source.into()], flags) {
        Ok(line) => line,
        Err(code) => return Ok(code),
    };
    Ok(open::ask(&found, &line))
}

/// `origin:path` is never a source (16 §4, §7): `origin` names the `sopen B` session's machine,
/// whose files B never chooses (deferred). A host really named so is `user@origin`.
fn refuse_origin_source(source: &str) -> Result<()> {
    if sopen::url::parse(source).is_some() {
        return Ok(());
    }
    match target::parse(source) {
        Ok(Target::Remote(spec))
            if spec.user.is_none() && spec.host == origin_proto::session::ORIGIN =>
        {
            bail!(Usage(
                origin_proto::session::ORIGIN_NOT_A_SOURCE.to_string()
            ))
        }
        _ => Ok(()),
    }
}

/// `--app` / `--hex` (`flag_name`) given an address: the usage line, saying where it opens.
fn address_not_a_file(flag_name: &str, source: &str, browser: bool) -> String {
    let opens = match browser {
        true => "the system browser",
        false => "an xtools window",
    };
    format!(
        "{flag_name} opens a file; {} is an address (it opens in {opens})",
        sopen::url::redacted(source)
    )
}

/// Opens `url` on this machine (09 §7): in an xtools window, until it is closed — or, with
/// `browser` (`--browser`) or no display here, in the system browser as before 09; and so after
/// §4's line when this process has no web engine (the window's view not made included). With
/// `hold` (HOST's half of a tunnel) it first checks that the tunnel's port — the address's —
/// listens on loopback only here, and refuses otherwise. The window then says the window cue,
/// the open cue and, closed here, the closed cue, and closes at the input's end
/// ([`address::run`]); the system browser says [`sopen::url::TUNNEL_OPEN`] alone and waits for
/// the input's end — the other side's sopen ending, however it ends.
fn open_url(url: &sopen::url::Url, hold: bool, browser: bool, dirs: &Dirs) -> Result<()> {
    use gui::web::address::{self, Shown, Way};
    if hold {
        forward::tunnel_port_is_private(url.port())?;
    }
    let shown = url.shown();
    let without = match address::way(browser, gui::display_available(), address::engine_here) {
        Way::Browser => None,
        Way::Fallback(why) => Some(why),
        Way::Window => {
            // The window's F-keys feed the macOS F-key switch (04 §6.2), as every window's do.
            gui::fkeys_for_run(dirs.state.clone());
            match address::run(url, hold, &gui::Hooks::from_env()?)? {
                Shown::Closed => return Ok(()),
                Shown::Unavailable(why) => Some(why),
            }
        }
    };
    if let Some(why) = without {
        // Ignoring a write error: HOST's half writes into a session that may be gone.
        let line = address::fallback_line(&why, &shown);
        let _ = writeln!(std::io::stderr(), "sopen: {line}");
    }
    sopen::url::open(url)?;
    if !hold {
        // The same line `println!` wrote, a write error ignored: nothing may read the output (a
        // closed pipe, a session gone), and the address is open all the same.
        let line = sopen::url::opened_line(&url.shown());
        sopen::url::write_cue(&mut std::io::stdout(), &line);
        return Ok(());
    }
    // Ignoring a write error: the other side may be gone already — its end is seen below.
    sopen::url::write_cue(&mut std::io::stdout(), sopen::url::TUNNEL_OPEN);
    // The end of the input, or an error reading it: either way the other side is gone.
    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
    Ok(())
}

/// SOURCE opened on this machine (spec §3): `--app`, `--hex`, then by its kind ([`route`]).
/// `to`: the `--target` given and `--here`, where a TUI's F12 opens its window (10 §7.1).
fn run_open(
    arg: &str,
    app_name: Option<&str>,
    hex: bool,
    to: (Option<&str>, bool),
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    // An address is never a path or `host:path` (run_source sends one to run_url first).
    if let Some(url) = sopen::url::parse(arg) {
        if app_name.is_some() || hex {
            bail!(Usage(format!(
                "--app and --hex open files; {} is an address",
                sopen::url::redacted(arg)
            )));
        }
        return open_url(&url.map_err(anyhow::Error::msg)?, false, false, dirs);
    }
    // The windows of this run feed the macOS F-key switch (04 §6.2), its files in the state
    // folder; nothing is read or started before the first window.
    gui::fkeys_for_run(dirs.state.clone());
    let target = target::parse(arg).map_err(anyhow::Error::msg)?;
    let (mut place, path) = Place::connect(&target, dirs, rec)?;
    let abs = match place.fs().realpath(&path) {
        Ok(abs) => abs,
        // ED-new (12 §11): nothing there — a new text file opens as an empty one of its name
        // would; any other path that names nothing is the error it was.
        Err(gone) => {
            let given = app_name.is_some() || hex;
            let Some((abs, start)) = new_text_run(&target, given) else {
                return Err(gone);
            };
            new_text_record(rec, &abs);
            return open_text(place, &target, &abs, start, to, dirs, rec);
        }
    };
    let stat = place.fs().stat(&abs)?;
    let (kind, sniff) = kind::detect_sniffed(place.fs(), &abs, &stat)?;
    rec.kind = Some(kind);
    rec.ext = kind::extension(remote::split_parent(&abs).1);
    rec.bytes = stat.size;
    rec.action = Some("open");
    sopen::debug!("{} is {}", place.display(&abs), kind.as_str());

    if let Some(app_name) = app_name {
        if stat.is_dir {
            bail!("--app opens files; {} is a directory", place.display(&abs));
        }
        return open_in_app(&mut place, &abs, app_name, dirs, rec);
    }
    if hex {
        if stat.is_dir {
            bail!("--hex opens files; {} is a directory", place.display(&abs));
        }
        return open_binary(place, &abs, stat.size, sniff, None, true, dirs, rec);
    }
    match route(kind) {
        Route::Browser => open_in_browser(place, &abs, dirs, rec),
        Route::Text => {
            let start = text_start(stat.size, false)?;
            open_text(place, &target, &abs, start, to, dirs, rec)
        }
        Route::Window => open_in_window(place, &abs, kind, sniff, dirs, rec),
        Route::Binary => open_binary(place, &abs, stat.size, sniff, None, false, dirs, rec),
    }
}

/// A text file that is not there yet (12 §11, ED-new), as SOURCE names it: a path on this machine
/// at which nothing is — not even a link — not ending in `/`, in a folder that is one, whose name
/// an empty file would be text by (`kind::classify`), with neither `--app` nor `--hex` (`given`).
/// Its path: the folder's real path and the name. Anything else is `None`, the error it was.
fn new_text(target: &Target, given: bool) -> Option<String> {
    let Target::Local(path) = target else {
        return None;
    };
    let path = path.to_str()?;
    if given || path.ends_with('/') {
        return None;
    }
    let (folder, name) = remote::split_parent(path);
    if matches!(name, "" | "." | "..") || kind::classify(name, Vec::new, 0) != Kind::Text {
        return None;
    }
    let mut fs = LocalFs::new();
    let folder = fs.realpath(folder).ok()?;
    if !fs.stat(&folder).ok()?.is_dir {
        return None;
    }
    let abs = remote::join(&folder, name);
    matches!(fs.lstat_opt(&abs), Ok(None)).then_some(abs)
}

/// [`new_text`] where an empty text file's run would be xtools's on it ([`new_text_starts`]): its
/// path and its start. Else `None`, the error it was. ED-new's whole rule, and the one both its
/// open (`run_open`) and the session's `--here` hint (`to_session`) ask: it reads the path, this
/// run's terminals and its hooks, and makes nothing.
fn new_text_run(target: &Target, given: bool) -> Option<(String, TextStart)> {
    let abs = new_text(target, given)?;
    let start = text_start(0, true).ok()?;
    new_text_starts(start.run, &start.hooks.state).then_some((abs, start))
}

/// Whether a new text file starts xtools's editor (ED-new), as `run` ([`text_run`]) and the
/// state the hooks read say: xtools's run, and a state that names no entry of its own (`open=`,
/// `edit=`), so the start is the new file's. 01 A2's route never took a path that names nothing,
/// nor did a state's own entry: either keeps the error it had.
fn new_text_starts(run: TextRun, state: &gui::State) -> bool {
    run != TextRun::Editor && state.open.is_none() && state.edit.is_none()
}

/// What the usage log records of a new text file (ED-new): text, its extension, no bytes.
fn new_text_record(rec: &mut Record, abs: &str) {
    rec.kind = Some(Kind::Text);
    rec.ext = kind::extension(remote::split_parent(abs).1);
    rec.bytes = 0;
    rec.action = Some("open");
}

/// How a text SOURCE starts (12 §11): [`text_run`] with the hooks it read (only with terminals: a
/// pipe's run reads nothing more than before), its size, and whether it is a new file not there
/// yet (ED-new), which opens as an empty file of its name.
struct TextStart {
    run: TextRun,
    hooks: gui::Hooks,
    size: u64,
    new: bool,
}

/// [`TextStart`] for a text of `size` bytes, `new` or not, in this run.
fn text_start(size: u64, new: bool) -> Result<TextStart> {
    // A `--from-origin` run opens text as a terminal's run does, in a window (16 §6): its own
    // input and output are a log, never the owner's terminal.
    let terminals = on_terminals() || sopen::origin::from_origin().is_some();
    let hooks = match terminals {
        true => gui::Hooks::from_env()?,
        false => gui::Hooks::default(),
    };
    let run = text_run(terminals, gui::display_available(), size, &hooks);
    Ok(TextStart {
        run,
        hooks,
        size,
        new,
    })
}

/// A text file (12 §11, E29, E33), as its start's [`text_run`] says: with input and output
/// terminals, xtools on its folder, the bar on it and its editor open, ending when that editor
/// closes — in the window as its folder opens, or with no display in this terminal ([`tui_on`]);
/// above 256 MiB its viewer, after §6.2's line; a new file (ED-new) its editor on an empty
/// buffer. Else 01 A2's route ([`open_in_editor`]), which reads no hook.
fn open_text(
    mut place: Place,
    target: &Target,
    abs: &str,
    start: TextStart,
    to: (Option<&str>, bool),
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let TextStart {
        run,
        mut hooks,
        size,
        new,
    } = start;
    let edit = match run {
        TextRun::Editor => return open_in_editor(&mut place, abs, Kind::Text, dirs, rec),
        TextRun::Xtools { tui: true, .. } => {
            let file = Some(FileStart {
                kind: Kind::Text,
                size,
                new,
            });
            return tui_on(place, target, abs, file, hooks, to, dirs, rec);
        }
        TextRun::Xtools { tui: false, edit } => edit,
    };
    let (folder, name) = remote::split_parent(abs);
    if !edit {
        eprintln!("sopen: {}", too_big_to_edit(name, size));
    }
    file_start(&mut hooks.state, name, edit, new);
    browse(place, folder, &hooks, dirs, rec)
}

/// Where a kind opens without `--app` / `--hex` (spec §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// The xtools file browser (§3a).
    Browser,
    /// Text (12 §11): xtools's editor with terminals, else VS Code / Zed, as [`text_run`] says.
    Text,
    /// The image or media window.
    Window,
    /// The binary dialog.
    Binary,
}

fn route(kind: Kind) -> Route {
    match kind {
        Kind::Directory => Route::Browser,
        Kind::Text => Route::Text,
        Kind::Image | Kind::Video | Kind::Audio => Route::Window,
        Kind::Other => Route::Binary,
    }
}

/// What `sopen <text file>` opens (12 §11, E29, E33; 10 §11 rows 5 and 6), `--app` and `--hex`
/// aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextRun {
    /// 01 A2's route: VS Code, else Zed, else the terminal editor ([`open_in_editor`]) — input or
    /// output not a terminal, or a hook that keeps the run without xtools (row 6).
    Editor,
    /// xtools on the file's folder, the bar on the file: with `edit` its editor open, xtools
    /// ending with it (E33), else — above 256 MiB — its viewer; in the window, or with no display
    /// (`tui`) in this terminal.
    Xtools { tui: bool, edit: bool },
}

/// [`TextRun`] for a text file of `size` bytes: `terminals` = input and output are terminals,
/// `display` = there is one here ([`gui::display_available`]), `hooks` the receipt hooks (read
/// only with terminals: a pipe's run reads nothing more than before).
fn text_run(terminals: bool, display: bool, size: u64, hooks: &gui::Hooks) -> TextRun {
    // Row 6: input or output not a terminal (a pipe, a launcher) — or a run the hooks keep
    // without a window.
    if !terminals || hooks.list || hooks.list_git || hooks.autosave || hooks.autoexport {
        return TextRun::Editor;
    }
    TextRun::Xtools {
        tui: !display,
        edit: edits(Kind::Text, size),
    }
}

/// Whether xtools opens a file of `kind` and `size` in its editor (12 §11, E13): text of at most
/// 256 MiB; any other file, and text above it, in its viewer.
fn edits(kind: Kind, size: u64) -> bool {
    kind == Kind::Text && size <= sopen::remote::HASH_CHECK_MAX
}

/// `--gui` with the window opening here (10 §11 row 2): with no `display`, §7.1's line
/// (`gui::term::NO_DISPLAY`, the TUI's status row) and exit 1, before anything is read; with
/// one, today's window.
fn window_here(display: bool) -> Result<()> {
    if !display {
        bail!("{}", gui::term::NO_DISPLAY);
    }
    Ok(())
}

/// The forward's automatic `--gui` ([`auto_gui`]), which XF turns on (10 §17 XF). Until then a
/// forward passes `--gui` only when the owner gave it (decided 2026-11-26): an automatic one
/// would turn HOST's fallbacks without a display — a folder to the editor, a file fetched and
/// its path printed — into exit 1, against §11 row 6, while before the flip HOST already opens
/// a window for a window kind when it can.
const AUTO_GUI: bool = false;

/// Whether a forward passes `--gui` (10 §7.3, T35; X2-gui): the owner gave it, or — once
/// [`AUTO_GUI`] is on — `auto` says so. Never with `--app` (§11 row 1).
fn forward_gui(gui: bool, app: bool, auto: impl FnOnce() -> bool) -> bool {
    !app && (gui || (AUTO_GUI && auto()))
}

/// XF's automatic `--gui`, behind [`AUTO_GUI`]: for a window run, `--hex` or the kind this
/// machine sees (`seen`, asked only then) opens in a window — a folder, an image, video or
/// audio, a binary. Text goes without it (§11 row 5: [`route`]'s `Text`): HOST's sopen picks —
/// xtools's editor there when `ssh -t` gives it a terminal (this side's input and output are
/// terminals), else 01 A2's editor; a kind not seen goes without it and HOST picks by kind. A run
/// the hooks (`hooks`, this side's: they travel to HOST) keep without a window — `SOPEN_LIST`,
/// `SOPEN_AUTOSAVE`, `SOPEN_AUTOEXPORT`, a binary dialog answered `save` or `cancel` — is no
/// window run (2026-11-26), nor is one whose hooks cannot be read here (HOST says why).
fn auto_gui(hex: bool, hooks: Option<&gui::Hooks>, seen: impl FnOnce() -> Option<Kind>) -> bool {
    let Some(hooks) = hooks else { return false };
    if hooks.list || hooks.list_git || hooks.autosave || hooks.autoexport {
        return false;
    }
    // `--hex` is the hex window whatever the dialog's answer (`gui::binary::open_file`).
    if hex {
        return true;
    }
    match seen().map(route) {
        Some(Route::Browser | Route::Window) => true,
        Some(Route::Binary) => {
            !matches!(hooks.choice, Some(gui::Choice::Save | gui::Choice::Cancel))
        }
        Some(Route::Text) | None => false,
    }
}

/// SOURCE's kind as this machine sees it before forwarding (X2-gui): a local folder or file by its
/// stat and its first bytes, as a local open reads them; a remote one by its name alone, where
/// the name decides it (`kind::by_extension`: an image, video or audio — a folder so named needs
/// a window as well — or text), never over ssh. Anything else is not seen: a remote name that
/// does not decide, a local special file (its bytes are not read), a read that fails.
fn seen_kind(source: &str) -> Option<Kind> {
    match target::parse(source).ok()? {
        Target::Local(path) => {
            let mut fs = LocalFs::new();
            let abs = fs.realpath(path.to_str()?).ok()?;
            let stat = fs.stat(&abs).ok()?;
            if !stat.is_dir && !stat.is_file {
                return None;
            }
            kind::detect(&mut fs, &abs, &stat).ok()
        }
        Target::Remote(spec) => kind::by_extension(&spec.path),
    }
}

/// What a folder run does (spec §3a), from the receipt hooks and whether there is a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderRun {
    /// `SOPEN_LIST`: print the listing.
    List,
    /// A scripted save or export: nothing to act on.
    Refuse,
    /// No display: the editor, as before owner message 12.
    Editor,
    /// The browser window.
    Browser,
}

fn folder_run(hooks: &gui::Hooks, display: bool) -> FolderRun {
    if hooks.list || hooks.list_git {
        FolderRun::List
    } else if hooks.autosave || hooks.autoexport {
        FolderRun::Refuse
    } else if !display {
        FolderRun::Editor
    } else {
        FolderRun::Browser
    }
}

/// A folder opens in the xtools file browser (spec §3a, owner message 12): two panels, Enter
/// shows a file in the viewer for its kind in the same window, F4 edits a text file in xtools's
/// editor and opens a folder in VS Code or Zed (Shift+F4: anything in VS Code or Zed). With
/// `SOPEN_LIST` the listing is printed instead of a window; with no display (Linux over ssh)
/// the folder opens in the editor CLI as before, and one line says why.
fn open_in_browser(mut place: Place, abs: &str, dirs: &Dirs, rec: &mut Record) -> Result<()> {
    let hooks = gui::Hooks::from_env()?;
    match folder_run(&hooks, gui::display_available()) {
        FolderRun::List => {
            let label = match &place {
                Place::Remote(spec, _) => Some(spec.label()),
                Place::Local(_) => None,
            };
            let lines = if hooks.list_git {
                // 02 §9: the git panel's first page as text (local and remote).
                let (destination, connect) = match &place {
                    Place::Remote(spec, _) => {
                        let destination = spec.destination();
                        let (spec, state) = (spec.clone(), dirs.state.clone());
                        let connect: gui::browser::Connect = std::sync::Arc::new(move || {
                            let fs = SftpRemote::connect(&spec, &state)?;
                            Ok(Box::new(fs) as Box<dyn RemoteFs + Send>)
                        });
                        (Some(destination), connect)
                    }
                    Place::Local(_) => {
                        let connect: gui::browser::Connect = std::sync::Arc::new(|| {
                            Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>)
                        });
                        (None, connect)
                    }
                };
                let git = gui::browser::git_connect(
                    destination,
                    label.clone(),
                    dirs.state.clone(),
                    connect,
                );
                gui::browser::git_listing(place.fs(), label.as_deref(), abs, &git)?
            } else {
                gui::browser::listing(place.fs(), label.as_deref(), abs)?
            };
            for line in lines {
                println!("{line}");
            }
            return Ok(());
        }
        // A scripted run ignores input: a browser no one can move through would wait forever.
        FolderRun::Refuse => bail!(
            "{} is a folder: SOPEN_AUTOSAVE / SOPEN_AUTOEXPORT act on a file (SOPEN_LIST prints \
             the folder's listing)",
            place.display(abs)
        ),
        FolderRun::Editor => {
            eprintln!(
                "sopen: no display for the file browser (DISPLAY / WAYLAND_DISPLAY unset); \
                 opening the folder in the editor"
            );
            return open_in_editor(&mut place, abs, Kind::Directory, dirs, rec);
        }
        FolderRun::Browser => {}
    }
    browse(place, abs, &hooks, dirs, rec)
}

/// The file browser's window on `folder` over `place` (spec §3a), with `hooks` — a text file's
/// start among them (12 §11) — until it closes.
fn browse(
    place: Place,
    folder: &str,
    hooks: &gui::Hooks,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let start = browser_for(place, folder, dirs);
    let outcome = gui::browser::open(start, hooks)?;
    rec.action = Some(outcome.action());
    rec.conflict = outcome.conflict;
    match outcome.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// Whether input and output are both terminals (10 §11 rows 3, 5 and 6).
fn on_terminals() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// `sopen --tui SOURCE` (10 §11 row 3, T39): xtools in this terminal ([`tui_on`]). Its input and
/// output must be the terminal: else a usage error (exit 2) before anything is read.
fn run_tui(
    source: &str,
    flag: Option<&str>,
    here: bool,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    if !on_terminals() {
        bail!(Usage(
            "--tui runs in a terminal: its input and output must be one".to_string()
        ));
    }
    // A window the switch opens feeds the macOS F-key switch, as any window of a run does.
    gui::fkeys_for_run(dirs.state.clone());
    let target = target::parse(source).map_err(anyhow::Error::msg)?;
    let (mut place, path) = Place::connect(&target, dirs, rec)?;
    let abs = match place.fs().realpath(&path) {
        Ok(abs) => abs,
        // ED-new (12 §11): nothing there — a new text file is its editor on an empty buffer, as
        // `sopen <new file>`'s run here; any other path that names nothing is the error it was.
        Err(gone) => {
            let (Some(abs), Ok(hooks)) = (new_text(&target, false), gui::Hooks::from_env()) else {
                return Err(gone);
            };
            let tui = TextRun::Xtools {
                tui: true,
                edit: true,
            };
            if !new_text_starts(tui, &hooks.state) {
                return Err(gone);
            }
            new_text_record(rec, &abs);
            let file = FileStart {
                kind: Kind::Text,
                size: 0,
                new: true,
            };
            return tui_on(
                place,
                &target,
                &abs,
                Some(file),
                hooks,
                (flag, here),
                dirs,
                rec,
            );
        }
    };
    let stat = place.fs().stat(&abs)?;
    let kind = if stat.is_dir {
        Kind::Directory
    } else {
        kind::detect_sniffed(place.fs(), &abs, &stat)?.0
    };
    rec.kind = Some(kind);
    rec.ext = kind::extension(remote::split_parent(&abs).1);
    rec.bytes = stat.size;
    rec.action = Some("open");
    let hooks = gui::Hooks::from_env()?;
    let file = (!stat.is_dir).then_some(FileStart {
        kind,
        size: stat.size,
        new: false,
    });
    tui_on(place, &target, &abs, file, hooks, (flag, here), dirs, rec)
}

/// A file SOURCE xtools starts on (12 §11): its kind and size, and whether it is a new file not
/// there yet (ED-new), which starts as an empty text file of its name.
#[derive(Debug, Clone, Copy)]
struct FileStart {
    kind: Kind,
    size: u64,
    new: bool,
}

/// xtools in this terminal on `abs` over `place` (10 §11 row 3, T39; 12 §11): a folder in its
/// file browser; a file (`file`: its kind and size) in its folder's, the bar on it — text of at
/// most 256 MiB in xtools's editor, xtools ending with it (E33), a new file's on an empty buffer
/// (ED-new); any other file, and text above it, in its viewer — unless `SOPEN_STATE` names its
/// own entry ([`file_start`]). `to`: the `--target` given and `--here`, where F12's window opens
/// (10 §7.1). `target` makes the browser again for a switch's state.
#[allow(clippy::too_many_arguments)]
fn tui_on(
    place: Place,
    target: &Target,
    abs: &str,
    file: Option<FileStart>,
    mut hooks: gui::Hooks,
    (flag, here): (Option<&str>, bool),
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let folder = match file {
        None => abs.to_string(),
        Some(FileStart { kind, size, new }) => {
            let (parent, name) = remote::split_parent(abs);
            let edit = edits(kind, size);
            if kind == Kind::Text && !edit {
                eprintln!("sopen: {}", too_big_to_edit(name, size));
            }
            file_start(&mut hooks.state, name, edit, new);
            parent.to_string()
        }
    };
    let start = browser_for(place, &folder, dirs);
    // The switch to HOST hands back a state, given to a browser made again on this place (10
    // §7.3): its folder over a new connection.
    let fresh: gui::term::Fresh = {
        let (target, dirs, folder) = (target.clone(), dirs.clone(), folder.clone());
        std::rc::Rc::new(move || {
            let (place, _) = Place::connect(&target, &dirs, &mut Record::default())?;
            Ok(browser_for(place, &folder, &dirs))
        })
    };
    let to = gui::term::Destination {
        here,
        target: flag.map(str::to_string),
        state_dir: dirs.state.clone(),
        fresh: Some(fresh),
    };
    let outcome = gui::term::open(start, &hooks, to)?;
    rec.action = Some(outcome.action());
    rec.conflict = outcome.conflict;
    match outcome.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// The entry xtools starts on for a file SOURCE named `name`, put in `state` (12 §11, E33; 10
/// T39) unless the state names its own: with `edit` ([`edits`]) the file in xtools's editor,
/// xtools ending with that editor (`edit=NAME`, `exit=editor`) — `new`, a file not there yet
/// whose read finding nothing opens an empty buffer (ED-new, `edit_new`); else its viewer
/// (`open=NAME`). A state's own entry is never new: its `edit=` of nothing is the error it was.
fn file_start(state: &mut gui::State, name: &str, edit: bool, new: bool) {
    if state.open.is_some() || state.edit.is_some() {
        return;
    }
    match edit {
        true => {
            state.edit = Some(name.to_string());
            state.exit_editor = true;
            state.edit_new = new;
        }
        false => state.open = Some(name.to_string()),
    }
}

/// §6.2's line for a text file xtools does not edit, over the limit (12 §11, E13): the size, the
/// limit and Shift+F4, said before its viewer opens.
fn too_big_to_edit(name: &str, size: u64) -> String {
    format!(
        "{name} is {}: the editor reads files of at most 256 MiB — opening its viewer; Shift+F4 \
         there opens VS Code / Zed",
        sopen::human(size)
    )
}

/// `sopen --here --gui --state-stdin -- FOLDER` (10 §7.3, X2-host): HOST's half of the switch.
/// The window needs a display here (§7.1's line, exit 1, before anything is read). The state is
/// the first line of the input, and FOLDER a folder — here or on another machine, as any SOURCE:
/// the switch sends one on its own machine as `<that machine>:/abs` (§7.3); a state this sopen
/// cannot take, a file or an address is a usage error (exit 2) before any window. The browser
/// opens at the state in a switched window ([`gui::switch_host`]), which prints the cue.
fn run_state_stdin(source: &str, dirs: &Dirs, rec: &mut Record) -> Result<()> {
    if sopen::url::parse(source).is_some() {
        bail!(Usage(format!(
            "--state-stdin opens a folder; {} is an address",
            sopen::url::redacted(source)
        )));
    }
    window_here(gui::display_available())?;
    let sent = gui::switch_host::read_state(&mut std::io::stdin().lock()).map_err(Usage)?;
    gui::fkeys_for_run(dirs.state.clone());
    let target = target::parse(source).map_err(anyhow::Error::msg)?;
    let (mut place, path) = Place::connect(&target, dirs, rec)?;
    let abs = place.fs().realpath(&path)?;
    if !place.fs().stat(&abs)?.is_dir {
        bail!(Usage(format!(
            "--state-stdin opens a folder; {} is not one",
            place.display(&abs)
        )));
    }
    rec.kind = Some(Kind::Directory);
    rec.action = Some("open");
    let hooks = gui::Hooks::from_env()?;
    let start = browser_for(place, &abs, dirs);
    // Another host's state is refused before any window: a usage error, as a refused line.
    let ran = gui::switch_host::run(start, &hooks, sent);
    let outcome = ran.map_err(|e| match e.downcast::<gui::switch_host::NotGiven>() {
        Ok(not) => Usage(not.0).into(),
        Err(e) => e,
    })?;
    rec.action = Some(outcome.action());
    rec.conflict = outcome.conflict;
    match outcome.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// The file browser's start on `abs` over `place`: its connections, the launch of VS Code, else
/// Zed (Shift+F4, and F4 on a folder), the host.
fn browser_for(place: Place, abs: &str, dirs: &Dirs) -> gui::browser::Start {
    let remote = match &place {
        Place::Remote(spec, _) => Some(spec.clone()),
        Place::Local(_) => None,
    };
    let connect: gui::browser::Connect = match remote.clone() {
        Some(spec) => {
            let state = dirs.state.clone();
            std::sync::Arc::new(move || {
                let fs = SftpRemote::connect(&spec, &state)?;
                Ok(Box::new(fs) as Box<dyn RemoteFs + Send>)
            })
        }
        None => std::sync::Arc::new(|| Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>)),
    };
    // The launch takes `remote` with it; the browser's start names the host from this copy.
    let host = remote.clone();
    let launch: gui::browser::Launch = std::sync::Arc::new(move |path: &str, is_dir: bool| {
        let editor = zed::choose(
            remote.is_some(),
            zed::locate_code(),
            zed::remote_ssh_installed,
            zed::locate,
        );
        let at = remote
            .as_ref()
            .map(|s| (s.user.as_deref(), s.host.as_str()));
        let name = zed::launch(&editor, at, path, is_dir)?;
        raise_editor(&editor, path);
        let shown = match &remote {
            Some(spec) => spec.display(path),
            None => path.to_string(),
        };
        let mut line = format!("opened {shown} in {name}");
        if let zed::Editor::Zed {
            code_cannot_remote: true,
            ..
        } = editor
        {
            line.push_str(" (VS Code has no Remote - SSH extension)");
        }
        Ok(line)
    });
    let (fs, _, _) = place.into_parts(dirs);
    browser_start(fs, connect, launch, host.as_ref(), abs, dirs)
}

/// What the browser starts from: the folder's connection and how to open more, the host (`None`
/// on this machine) both as results are printed (`label`, an IPv6 host bracketed) and as `ssh`
/// takes it (`destination`, unbracketed), the folder, and sopen's cache and state folders.
fn browser_start(
    fs: Box<dyn RemoteFs + Send>,
    connect: gui::browser::Connect,
    launch: gui::browser::Launch,
    remote: Option<&RemoteSpec>,
    abs: &str,
    dirs: &Dirs,
) -> gui::browser::Start {
    gui::browser::Start {
        fs,
        label: remote.map(RemoteSpec::label),
        destination: remote.map(RemoteSpec::destination),
        abs: abs.to_string(),
        cache: dirs.cache.clone(),
        state_dir: dirs.state.clone(),
        git: Some(gui::browser::git_connect(
            remote.map(RemoteSpec::destination),
            remote.map(RemoteSpec::label),
            dirs.state.clone(),
            connect.clone(),
        )),
        connect,
        launch,
    }
}

/// After a folder or file was handed to `editor`: on KDE Plasma its window is brought to the
/// user (spec §3, owner message 11) — for the CLI's editor route and the browser's F4 alike.
fn raise_editor(editor: &zed::Editor, abs: &str) {
    let which = match editor {
        zed::Editor::Code(_) => raise::Editor::Code,
        zed::Editor::Zed { .. } => raise::Editor::Zed,
        zed::Editor::Neither { .. } => return,
    };
    raise::editor_window(which, &raise::opened_name(abs));
}

/// The terminal's progress line ([`Progress`]) for the binary route's windowless transfers.
#[derive(Default)]
struct Meter(Option<Progress>);

impl gui::binary::Meter for Meter {
    fn start(&mut self, label: &str) {
        self.0 = Some(Progress::new(label));
    }
    fn bytes(&mut self, done: u64, total: u64) {
        if let Some(p) = self.0.as_mut() {
            p.bytes(done, total);
        }
    }
    fn finish(&mut self) {
        if let Some(mut p) = self.0.take() {
            p.finish();
        }
    }
}

/// A file sopen has no window for, or any file with `--hex` (spec §6a): the library's route
/// ([`gui::binary::open_file`]) over this file's connection, which becomes the hex window's
/// stream for a remote file (06 §7.5). `sniff` = the bytes the kind sniff read of it; `fetched`
/// = already in the cache (a `.ts` that turned out not to be media).
#[allow(clippy::too_many_arguments)]
fn open_binary(
    place: Place,
    abs: &str,
    size: u64,
    sniff: u64,
    fetched: Option<Fetched>,
    hex: bool,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let hooks = gui::Hooks::from_env()?;
    let (_, name) = remote::split_parent(abs);
    let info = gui::binary::Info {
        title: place.display(abs),
        name: name.to_string(),
        size,
        local: fetched.is_some() || matches!(place, Place::Local(_)),
    };
    // `--hex`: the hex window of its own turns into the browser on its last Esc (M40-esc).
    let folder = hex.then(|| folder_for(&place, dirs));
    let (fs, reconnect, label) = place.into_parts(dirs);
    let source = gui::binary::FileSource::new(fs, reconnect, label, abs, &dirs.cache, fetched)
        .sniffed(sniff);
    let out = gui::binary::open_file(
        info,
        source,
        &hooks,
        hex,
        gui::display_available(),
        &mut Meter::default(),
        Box::new(gui::binary::NativeChooser),
        &mut |window| gui::binary::run_on_screen(window, &hooks),
        folder,
    )?;
    if let Some(ms) = out.fetch_ms {
        rec.fetch_ms = ms;
    }
    if let Some(action) = out.action {
        rec.action = Some(action);
    }
    rec.conflict = out.conflict;
    match out.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// Images and media open in an xtools window (spec §6, §7). A remote one opens through a
/// stream on this connection, whatever its size: nothing is fetched first ([`open_streamed`], 06
/// §13). A local image is copied into the cache (Save needs the bytes as opened); local media is
/// played in place. Without a display (Linux over ssh) and with no scripted save or export, the
/// file is fetched (a local image copied) and the copy's path printed instead. `sniff` = the
/// bytes the kind sniff read of it.
fn open_in_window(
    mut place: Place,
    abs: &str,
    kind: Kind,
    sniff: u64,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let hooks = gui::Hooks::from_env()?;
    let remote = matches!(place, Place::Remote(..));
    let windowless = !gui::display_available() && !hooks.autosave && !hooks.autoexport;
    if window_streams(remote, windowless) {
        return open_streamed(place, abs, kind, sniff, dirs, rec, &hooks);
    }
    let mut fetched = None;
    let (local, at) = match (&place, kind) {
        (Place::Local(_), Kind::Video | Kind::Audio) => {
            let at = place.fs().stat(abs)?;
            (PathBuf::from(abs), at)
        }
        _ => {
            // A copy with unsaved edits (an earlier `--app` / editor session) is kept, not
            // replaced by this fetch; the window repeats where it went.
            let copy = fetch_to_cache(&mut place, abs, dirs, rec)?;
            let local = copy.claim.local.clone();
            let at = copy.at;
            fetched = Some(copy);
            (local, at)
        }
    };
    let kind = kind::refine_local(&local, abs, kind);
    rec.kind = Some(kind);
    if kind == Kind::Other {
        // A `.ts` ffprobe cannot read as media: the binary dialog, on the copy already here.
        return open_binary(place, abs, at.size, 0, fetched, false, dirs, rec);
    }
    let notices = fetched
        .as_ref()
        .map(|f| f.notices.clone())
        .unwrap_or_default();
    // Held until the window closes (media plays from the copy).
    let _claim = fetched.map(|f| f.claim);
    if windowless {
        println!(
            "no display for a window (DISPLAY / WAYLAND_DISPLAY unset); {}",
            local.display()
        );
        return Ok(());
    }
    let known = place.display(abs);
    let folder = folder_for(&place, dirs);
    let origin = place.into_origin(abs, at, dirs);
    let outcome = open_copy(kind, origin, &local, &known, dirs, &hooks, notices, folder)?;
    rec.action = Some(outcome.action());
    rec.conflict = outcome.conflict;
    match outcome.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// Whether an image, a video or a sound opens through a stream (06 §13 W8b): a remote one that
/// a window shows, or that a scripted save or export reads. A local file is read in place; with
/// no window and nothing scripted, the file is fetched and its path printed (nothing to stream
/// to).
fn window_streams(remote: bool, windowless: bool) -> bool {
    remote && !windowless
}

/// A remote image, video or sound in its window through a stream on the open's own connection
/// (06 §13 W8b), as the browser's Enter opens it: nothing is fetched, whatever its size, and the
/// window's `Origin` connects on its first use (a Save). An image's window reads its header, then
/// the file, and becomes the hex window on the same stream where it gives way (Hex view, a file
/// that does not decode: 06 §7.3). A video or a sound is read through its byte server's URLs (06
/// §7.4); a `.ts` is probed through its `play` URL first, and one ffprobe cannot read as media
/// goes to the binary dialog, as any other file does — on a connection of its own, the stream's
/// closed.
fn open_streamed(
    place: Place,
    abs: &str,
    kind: Kind,
    sniff: u64,
    dirs: &Dirs,
    rec: &mut Record,
    hooks: &gui::Hooks,
) -> Result<()> {
    let folder = folder_for(&place, dirs);
    let Place::Remote(spec, conn) = place else {
        bail!("{abs} is on this machine: it is read in place, not streamed");
    };
    let dial: gui::browser::Connect = {
        let (spec, state) = (spec.clone(), dirs.state.clone());
        std::sync::Arc::new(move || {
            let fs = SftpRemote::connect(&spec, &state)?;
            Ok(Box::new(fs) as Box<dyn RemoteFs + Send>)
        })
    };
    let opened = gui::streamed::standalone(conn, &spec.label(), abs, kind, sniff, dial.clone())?;
    let outcome = match opened {
        gui::streamed::Standalone::Image {
            origin,
            source,
            switch,
        } => {
            // ← / → walk the folder over connections of the file's own host (08 §4a).
            let walk = gui::image::walk::Walk::remote(
                dial.clone(),
                spec.label(),
                dirs.cache.clone(),
                hooks.clone(),
            );
            let (switch, walk) = (Some(switch), Some(walk.with_folder(Some(folder))));
            gui::image::open_stream(origin, source, &dirs.cache, hooks, Vec::new(), switch, walk)?
        }
        gui::streamed::Standalone::Media { origin, source } => {
            // `<` / `>` walk the folder over connections of the file's own host (17 §5).
            let walk = gui::image::walk::Walk::remote_media(
                dial.clone(),
                spec.label(),
                dirs.cache.clone(),
                hooks.clone(),
            );
            let walk = Some(walk.with_folder(Some(folder)));
            gui::media::open_stream(origin, source, &dirs.cache, &dirs.state, hooks, walk)?
        }
        gui::streamed::Standalone::NotMedia { size } => {
            // A `.ts` ffprobe does not read as media: the binary dialog, as any other file, on
            // a connection of its own (the stream's is closed).
            rec.kind = Some(Kind::Other);
            let fs = SftpRemote::connect(&spec, &dirs.state).map_err(refusal_said)?;
            let place = Place::Remote(spec, Box::new(fs));
            return open_binary(place, abs, size, sniff, None, false, dirs, rec);
        }
    };
    rec.action = Some(outcome.action());
    rec.conflict = outcome.conflict;
    match outcome.refused {
        Some(message) => Err(Refused(message).into()),
        None => Ok(()),
    }
}

/// How a window of its own on a file of `place` opens the file browser on a folder at its last
/// Esc (M40-esc): the browser's start over a connection of its own — to the file's host, or on
/// this machine (`here`: a file dropped on the window is this machine's) — made on the walk's
/// worker, as [`tui_on`]'s `fresh` makes a browser later.
fn folder_for(place: &Place, dirs: &Dirs) -> gui::image::walk::Folder {
    let remote = match place {
        Place::Remote(spec, _) => Some(spec.clone()),
        Place::Local(_) => None,
    };
    let dirs = dirs.clone();
    std::sync::Arc::new(move |folder: &str, here: bool| {
        let place = match remote.as_ref().filter(|_| !here) {
            Some(spec) => {
                let fs = SftpRemote::connect(spec, &dirs.state).map_err(refusal_said)?;
                Place::Remote(spec.clone(), Box::new(fs))
            }
            None => Place::Local(LocalFs::new()),
        };
        Ok(browser_for(place, folder, &dirs))
    })
}

/// The image or media window on `local` — the file itself, or its copy in sopen's cache — of
/// the file its owner knows as `known` (`host:/abs`, or the local path), which is how every
/// error from here names it: each message is built with that name, never with the copy's path.
/// `folder`: the browser its last Esc opens (M40-esc).
#[allow(clippy::too_many_arguments)]
fn open_copy(
    kind: Kind,
    origin: gui::Origin,
    local: &Path,
    known: &str,
    dirs: &Dirs,
    hooks: &gui::Hooks,
    notices: Vec<String>,
    folder: gui::image::walk::Folder,
) -> Result<gui::Outcome> {
    let cache = &dirs.cache;
    if kind == Kind::Image {
        let bytes = std::fs::read(local).with_context(|| format!("cannot read {known}"))?;
        let file = gui::image::ImageFile::new(origin, bytes, cache);
        gui::image::open(file, hooks, notices, Some(folder))
    } else {
        // Names the file by its origin, which is `known`; its place kept in the state folder
        // (17 §5's resume).
        gui::media::open(
            origin,
            local,
            cache,
            &dirs.state,
            hooks,
            notices,
            Some(folder),
        )
    }
}

fn open_in_editor(
    place: &mut Place,
    abs: &str,
    kind: Kind,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    let is_remote = matches!(place, Place::Remote(..));
    let editor = zed::choose(
        is_remote,
        zed::locate_code(),
        zed::remote_ssh_installed,
        zed::locate,
    );
    let code_cannot_remote = match editor {
        zed::Editor::Neither { code_cannot_remote } => code_cannot_remote,
        _ => {
            if matches!(
                editor,
                zed::Editor::Zed {
                    code_cannot_remote: true,
                    ..
                }
            ) {
                eprintln!("VS Code has no Remote - SSH extension; opening in Zed");
            }
            let remote = match &*place {
                Place::Remote(spec, _) => Some((spec.user.as_deref(), spec.host.as_str())),
                Place::Local(_) => None,
            };
            let name = zed::launch(&editor, remote, abs, kind == Kind::Directory)?;
            println!("opened {} in {name}", place.display(abs));
            raise_editor(&editor, abs);
            return Ok(());
        }
    };
    let no_code = if code_cannot_remote {
        "VS Code has no Remote - SSH extension"
    } else {
        "VS Code was not found"
    };
    if kind == Kind::Directory {
        let (names, fixed) = zed::candidates(zed::Os::current());
        let mut looked: Vec<&str> = names.to_vec();
        looked.extend_from_slice(fixed);
        bail!(
            "without a display a folder opens in VS Code or Zed; {no_code} and Zed was not found (looked for {}); install an editor",
            looked.join(", ")
        );
    }
    // A `$VISUAL` / `$EDITOR` that is sopen would take this same route again: refused before
    // anything is fetched (12 §11).
    let would_pass = matches!(place, Place::Local(_)).then(|| Path::new(abs));
    zed::refuse_sopen(&place.display(abs), would_pass)?;
    let editor = zed::terminal_editor();
    match place {
        Place::Local(_) => {
            zed::run_terminal_editor(Path::new(abs))?;
            rec.action = Some("save");
            Ok(())
        }
        Place::Remote(..) => {
            let shown = place.display(abs);
            let Fetched { claim, at, .. } = fetch_to_cache(place, abs, dirs, rec)?;
            let local = &claim.local;
            eprintln!(
                "{no_code} and Zed was not found; editing a copy with {}",
                editor.to_string_lossy()
            );
            if let Err(e) = zed::run_terminal_editor(local) {
                return Err(keep_edits(local, &at, e.context("not uploaded")));
            }
            if !edited(local, &at)? {
                println!("no changes; {shown} untouched");
                rec.action = Some("discard");
                return Ok(());
            }
            upload_back(place.fs(), &shown, &claim, abs, &at, rec)
        }
    }
}

fn open_in_app(
    place: &mut Place,
    abs: &str,
    app_name: &str,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    if let Place::Local(_) = place {
        // A local file is edited in place; there is nothing to upload.
        app::open_with(app_name, Path::new(abs))?;
        println!("opened {abs} in {app_name}");
        return Ok(());
    }
    let shown = place.display(abs);
    // The claim is held until this returns: the whole app session.
    let Fetched { claim, at, .. } = fetch_to_cache(place, abs, dirs, rec)?;
    let local = &claim.local;
    app::open_with(app_name, local)?;
    eprintln!(
        "opened {shown} in {app_name} (local copy {})",
        local.display()
    );
    let stdin = std::io::stdin();
    let decision = match app::prompt(&mut stdin.lock(), &mut std::io::stderr()) {
        Ok(decision) => decision,
        Err(e) => return Err(keep_edits(local, &at, e.context("not uploaded"))),
    };
    if !edited(local, &at)? {
        println!("no changes; {shown} untouched");
        rec.action = Some("discard");
        return Ok(());
    }
    if decision == app::Decision::Discard {
        // Out of the way of the next fetch, but not deleted.
        let keep = cache::set_aside(local)?;
        println!(
            "discarded; {shown} untouched (your edited copy is at {})",
            keep.display()
        );
        rec.action = Some("discard");
        return Ok(());
    }
    upload_back(place.fs(), &shown, &claim, abs, &at, rec)
}

/// Does the fetched copy differ from what was fetched?
fn edited(local: &Path, at: &Stat) -> Result<bool> {
    Ok(Some(app::file_hash(local)?) != at.sha256)
}

/// A step after the fetch failed: an edited copy moves aside (no later fetch can overwrite it)
/// and the error says where it is.
fn keep_edits(local: &Path, at: &Stat, e: anyhow::Error) -> anyhow::Error {
    match edited(local, at) {
        Ok(true) => match cache::set_aside(local) {
            Ok(keep) => anyhow::anyhow!("{e:#} — your edited copy is at {}", keep.display()),
            Err(move_err) => e.context(format!("{move_err:#}")),
        },
        _ => e,
    }
}

/// Conflict-safe upload of an edited copy (spec §5). Whenever it does not land — a conflict
/// (exit 3) or any failure — the edit is moved aside to `<copy>.conflict-<stamp>` first, so the
/// next fetch cannot overwrite it, and the error prints that path. A save that lands is what
/// the copy holds from now on (its record).
fn upload_back(
    fs: &mut dyn RemoteFs,
    shown: &str,
    copy: &cache::Claim,
    abs: &str,
    at: &Stat,
    rec: &mut Record,
) -> Result<()> {
    let local = &copy.local;
    // The run is a save attempt from here on, whether it lands, conflicts or fails.
    rec.action = Some("save");
    match fs.write_atomic(local, abs, at.fingerprint()) {
        Ok(WriteOutcome::Written { now, notes }) => {
            if let Some(sha) = &now.sha256 {
                if let Err(e) = copy.record(sha) {
                    sopen::debug!("not recorded: {e:#}");
                }
            }
            println!("saved {shown}");
            for note in notes {
                eprintln!("sopen: {note}");
            }
            Ok(())
        }
        Ok(WriteOutcome::Conflict { reason, notes, .. }) => {
            rec.conflict = true;
            let keep = cache::set_aside(local)?;
            let mut msg = format!(
                "{shown} changed since it was fetched ({reason}); not uploaded — your copy is at {}",
                keep.display()
            );
            for note in notes {
                msg.push_str(&format!("; {note}"));
            }
            Err(Refused(msg).into())
        }
        Err(e) => {
            let keep = cache::set_aside(local).with_context(|| format!("{e:#}"))?;
            Err(anyhow::anyhow!(failed_upload(&e, &keep)))
        }
    }
}

/// The one line for a save that failed. A request that got no reply is "outcome unknown —
/// check <path>" — never "not uploaded".
fn failed_upload(e: &anyhow::Error, keep: &Path) -> String {
    match remote::outcome_unknown(e) {
        Some(unknown) => format!(
            "{unknown}; your copy is at {} (cause: {})",
            keep.display(),
            e.root_cause()
        ),
        None => format!("{e:#}; your copy is at {}", keep.display()),
    }
}

fn run_cut(
    arg: &str,
    start: &str,
    end: &str,
    crop: Option<&str>,
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    rec.action = Some("cut");
    refuse_origin_source(arg)?;
    let tools = ffmpeg::resolve()?;
    let req = CutRequest {
        in_s: ffmpeg::parse_time(start)?,
        out_s: ffmpeg::parse_time(end)?,
        crop: crop.map(str::parse::<Rect>).transpose()?,
    };
    if req.out_s <= req.in_s {
        bail!("OUT ({end}) must be after IN ({start})");
    }
    let target = target::parse(arg).map_err(anyhow::Error::msg)?;
    let (mut place, path) = Place::connect(&target, dirs, rec)?;
    let abs = place.fs().realpath(&path)?;
    let stat = place.fs().stat(&abs)?;
    let (dir, name) = remote::split_parent(&abs);
    let (dir, name) = (dir.to_string(), name.to_string());
    if stat.is_dir {
        bail!("{} is a directory", place.display(&abs));
    }
    rec.kind = Some(cut::media_kind_of(&name)?);
    rec.ext = kind::extension(&name);
    rec.bytes = stat.size;
    // A fetched source stays claimed until the cut is published.
    let (src, _claim) = match place {
        Place::Local(_) => (PathBuf::from(&abs), None),
        Place::Remote(..) => {
            let fetched = fetch_to_cache(&mut place, &abs, dirs, rec)?;
            (fetched.claim.local.clone(), Some(fetched.claim))
        }
    };
    // What an export left when its sopen was killed goes first.
    cache::sweep_stale_jobs(&dirs.cache);
    let mut progress = Progress::new(format!("cutting {name}"));
    let result = cut::cut_and_publish(
        place.fs(),
        &tools,
        &src,
        &dir,
        &name,
        &req,
        &cache::exports_root(&dirs.cache),
        &mut |f| progress.fraction(f),
    );
    progress.finish();
    let final_name = result?;
    println!("{}", place.display(&remote::join(&dir, &final_name.name)));
    // Never lost silently: what the export did not keep (also in the window before Export).
    for note in &final_name.notes {
        eprintln!("sopen: {note}");
    }
    Ok(())
}

/// `sopen stems SOURCE [--model PATH]` (spec §7a): the shape and rules of `sopen cut` — local or
/// `host:path`, a remote file fetched into the cache, always on this machine — then the voice
/// and the music published next to SOURCE as new files, their paths printed voice first.
/// `(work_dir, wait_to_publish)` = the hidden flags of the window's child
/// ([`stems::spawn_child`]): the parent's work folder, and the go-ahead before publishing.
fn run_stems(
    arg: &str,
    model: Option<&Path>,
    (work_dir, wait_to_publish): (Option<&Path>, bool),
    dirs: &Dirs,
    rec: &mut Record,
) -> Result<()> {
    rec.action = Some("stems");
    refuse_origin_source(arg)?;
    if !stems::AVAILABLE {
        bail!("this sopen was built without voice/music separation (cargo feature `stems`)");
    }
    // The window's child: its parent's work folder must be what the parent made — an empty
    // folder — since a parent that goes away has it removed whole. From here on, the end of
    // stdin before the go-ahead stops the child.
    let parent = match work_dir.filter(|_| wait_to_publish) {
        Some(work) => {
            let empty = std::fs::symlink_metadata(work).is_ok_and(|m| m.is_dir())
                && std::fs::read_dir(work).is_ok_and(|mut d| d.next().is_none());
            if !empty {
                bail!("--work-dir {} is not an empty folder", work.display());
            }
            let input = std::io::BufReader::new(std::io::stdin());
            Some(stems::child::watch_parent(input, Some(work.to_path_buf())))
        }
        None => None,
    };
    let tools = ffmpeg::resolve()?;
    // Checked before anything is fetched: a missing model wastes no download.
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).ok();
    let model = stems::find_model(model, std::env::var_os(stems::MODEL_ENV), exe.as_deref())?;
    let target = target::parse(arg).map_err(anyhow::Error::msg)?;
    let (mut place, path) = Place::connect(&target, dirs, rec)?;
    let abs = place.fs().realpath(&path)?;
    let stat = place.fs().stat(&abs)?;
    let (dir, name) = remote::split_parent(&abs);
    let (dir, name) = (dir.to_string(), name.to_string());
    if stat.is_dir {
        bail!("{} is a directory", place.display(&abs));
    }
    rec.kind = Some(stems::media_kind_of(&name)?);
    rec.ext = kind::extension(&name);
    rec.bytes = stat.size;
    // A fetched source stays claimed until both stems are published.
    let (src, _claim) = match place {
        Place::Local(_) => (PathBuf::from(&abs), None),
        Place::Remote(..) => {
            let fetched = fetch_to_cache(&mut place, &abs, dirs, rec)?;
            (fetched.claim.local.clone(), Some(fetched.claim))
        }
    };
    // Its own work folder holds a job lock while it runs: a stems run killed (Ctrl-C) leaves the
    // folder to the next start's sweep, which goes first. A window's child works in the
    // window's folder, locked by the window.
    let (work, job) = match work_dir {
        Some(work) => (work.to_path_buf(), None),
        None => {
            cache::sweep_stale_jobs(&dirs.cache);
            let work = cache::exports_root(&dirs.cache).join(remote::random_hex());
            let job = cache::JobLock::take(&work)?;
            cache::private_dir(&work)?;
            (work, Some(job))
        }
    };
    let owned = job.is_some();
    let result = separate(
        &mut place,
        &tools,
        &model,
        &src,
        &dir,
        &name,
        &work,
        parent.as_ref(),
    );
    if owned {
        let _ = std::fs::remove_dir_all(&work);
    } else {
        // The parent's folder, empty again: gone even if the parent is.
        let _ = std::fs::remove_dir(&work);
    }
    drop(job);
    let published = result?;
    println!("{}", place.display(&remote::join(&dir, &published.voice)));
    println!("{}", place.display(&remote::join(&dir, &published.music)));
    for note in &published.notes {
        eprintln!("sopen: {note}");
    }
    Ok(())
}

#[cfg(feature = "stems")]
#[allow(clippy::too_many_arguments)]
fn separate(
    place: &mut Place,
    tools: &ffmpeg::Tools,
    model: &Path,
    src: &Path,
    dir: &str,
    name: &str,
    work: &Path,
    parent: Option<&std::sync::mpsc::Receiver<String>>,
) -> Result<stems::Published> {
    // One line per finished piece on stderr, parseable (`stems::PieceProgress`): the window
    // reads them from its child. A terminal sees one line updated in place.
    let tty = std::io::stderr().is_terminal();
    let mut shown = false;
    let mut progress = |p: &stems::PieceProgress| {
        if tty {
            eprint!("\r\x1b[2K{}", p.line());
            shown = true;
        } else {
            eprintln!("{}", p.line());
        }
        let _ = std::io::stderr().flush();
    };
    let mut before_publish = || -> Result<()> {
        if let Some(parent) = parent {
            eprintln!("{}", stems::READY_LINE);
            let line = parent.recv().unwrap_or_default();
            stems::child::go_ahead(&line)?;
        }
        Ok(())
    };
    let result = stems::separate_and_publish(
        place.fs(),
        tools,
        model,
        src,
        dir,
        name,
        &stems::Options::default(),
        work,
        &mut before_publish,
        &mut progress,
    );
    if shown {
        eprintln!();
    }
    result
}

#[cfg(not(feature = "stems"))]
#[allow(clippy::too_many_arguments)]
fn separate(
    _: &mut Place,
    _: &ffmpeg::Tools,
    _: &Path,
    _: &Path,
    _: &str,
    _: &str,
    _: &Path,
    _: Option<&std::sync::mpsc::Receiver<String>>,
) -> Result<stems::Published> {
    unreachable!("run_stems refuses first without the `stems` feature")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The origin of `abs` posing as host `box`, and the hooks of a run without a window.
    fn boxed(abs: &str) -> (gui::Origin, gui::Hooks) {
        use remote::RemoteFs as _;
        let mut fs = LocalFs::new();
        // Any file's stat: nothing here gets as far as comparing it.
        let at = fs.stat(env!("CARGO_MANIFEST_DIR")).unwrap();
        let fs: Box<dyn remote::RemoteFs + Send> = Box::new(fs);
        let origin = gui::Origin::new(fs, None, Some("box".to_string()), abs.to_string(), at);
        let hooks = gui::Hooks {
            autosave: true,
            ..Default::default()
        };
        (origin, hooks)
    }

    /// A remote file opened from the command line is read from its copy in sopen's cache; what
    /// fails on the copy is said about the file as its owner knows it, `host:/abs`, and the
    /// copy's path is not on the terminal. An image whose copy cannot be read; a video ffprobe
    /// cannot read (needs ffmpeg: skipped without it, unless `SOPEN_REQUIRE_FFMPEG` is set).
    #[test]
    fn a_failed_open_names_the_file_as_host_abs_never_its_cache_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("cache");
        std::fs::create_dir_all(cache.join("box/data")).unwrap();
        let said = |kind: Kind, name: &str| -> String {
            let copy = cache.join("box/data").join(name);
            let abs = format!("/data/{name}");
            let (origin, hooks) = boxed(&abs);
            let known = format!("box:{abs}");
            let dirs = Dirs {
                cache: cache.clone(),
                state: tmp.path().join("state"),
            };
            let folder = folder_for(&Place::Local(LocalFs::new()), &dirs);
            let e = open_copy(
                kind,
                origin,
                &copy,
                &known,
                &dirs,
                &hooks,
                Vec::new(),
                folder,
            )
            .expect_err("nothing to open");
            let said = format!("{e:#}");
            assert!(
                !said.contains(cache.to_str().unwrap()),
                "the cache copy is named: {said}"
            );
            said
        };
        // No copy there: the read fails.
        let image = said(Kind::Image, "gone.png");
        assert!(
            image.starts_with("cannot read box:/data/gone.png: "),
            "{image}"
        );
        match sopen::ffmpeg::resolve() {
            Ok(_) => {}
            Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
                panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
            }
            Err(e) => return eprintln!("skipping: {e}"),
        }
        std::fs::write(cache.join("box/data/k_zero.mp4"), b"").unwrap();
        let video = said(Kind::Video, "k_zero.mp4");
        assert!(
            video.starts_with("ffprobe cannot read box:/data/k_zero.mp4: "),
            "{video}"
        );
    }

    #[test]
    fn cli_shapes() {
        Cli::command_for_test().debug_assert();
        let cli = Cli::try_parse_from(["sopen", "box:/a.bin", "--app", "ImHex"]).unwrap();
        assert_eq!(cli.source.as_deref(), Some("box:/a.bin"));
        assert_eq!(cli.app.as_deref(), Some("ImHex"));
        assert!(cli.target.is_none() && !cli.here && !cli.hex);
        let cli = Cli::try_parse_from(["sopen", "--hex", "box:/a.txt"]).unwrap();
        assert!(cli.hex && cli.app.is_none());
        assert_eq!(cli.source.as_deref(), Some("box:/a.txt"));
        // As HOST's sopen is given it.
        let cli = Cli::try_parse_from(["sopen", "--here", "--hex", "--", "-x.bin"]).unwrap();
        assert!(cli.hex && cli.here);
        assert_eq!(cli.source.as_deref(), Some("-x.bin"));
        assert!(Cli::try_parse_from(["sopen", "--hex", "--app", "ImHex", "a"]).is_err());
        let cli = Cli::try_parse_from(["sopen", "--target", "me@box", "src:/a.png"]).unwrap();
        assert_eq!(cli.target.as_deref(), Some("me@box"));
        assert_eq!(cli.source.as_deref(), Some("src:/a.png"));
        assert!(Cli::try_parse_from(["sopen", "--here", "--target", "box", "a"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "--target", "box", "cut", "a", "1", "2"]).is_err());
        // `--tui` (10 §11 row 3): with `--here` or `--target` (where F12 opens the window), never
        // with a flag that opens something else.
        let cli = Cli::try_parse_from(["sopen", "--tui", "--here", "box:~/p"]).unwrap();
        assert!(cli.tui && cli.here && !cli.hex);
        let cli = Cli::try_parse_from(["sopen", "--tui", "--target", "me@box", "."]).unwrap();
        assert!(cli.tui && cli.target.as_deref() == Some("me@box"));
        for other in [&["--app", "X"][..], &["--hex"], &["--browser"]] {
            let args = ["sopen", "--tui"].into_iter().chain(other.iter().copied());
            assert!(Cli::try_parse_from(args.chain(["a"])).is_err(), "{other:?}");
        }
        assert!(!Cli::try_parse_from(["sopen", "a"]).unwrap().tui);
        // `--gui` (10 §11 row 2): as HOST's sopen is given it, with `--hex` (the hex window) or
        // a target; never beside `--app` or `--tui`, the rows that open something else.
        let cli = Cli::try_parse_from(["sopen", "--here", "--gui", "--", "/srv/dir"]).unwrap();
        assert!(cli.gui && cli.here && !cli.tui);
        assert_eq!(cli.source.as_deref(), Some("/srv/dir"));
        let cli = Cli::try_parse_from(["sopen", "--here", "--gui", "--hex", "--", "a"]).unwrap();
        assert!(cli.gui && cli.hex);
        assert!(Cli::try_parse_from(["sopen", "--gui", "--target", "box", "a"]).is_ok());
        for other in [&["--app", "X"][..], &["--tui"]] {
            let args = ["sopen", "--gui"].into_iter().chain(other.iter().copied());
            assert!(Cli::try_parse_from(args.chain(["a"])).is_err(), "{other:?}");
        }
        assert!(!Cli::try_parse_from(["sopen", "a"]).unwrap().gui);
        // `--browser` (09 §7), as typed and as HOST's half of a tunnel is given it.
        let cli = Cli::try_parse_from(["sopen", "--browser", "http://x/"]).unwrap();
        assert!(cli.browser && !cli.hold_until_eof);
        let held = ["--here", "--hold-until-eof", "--browser", "--", "http://x/"];
        let cli = Cli::try_parse_from(std::iter::once("sopen").chain(held)).unwrap();
        assert!(cli.browser && cli.hold_until_eof && cli.here);
        assert_eq!(cli.source.as_deref(), Some("http://x/"));
        // Not beside a mode that opens no address: refused, never ignored.
        for mode in [
            &["--selftest-audio", "a.wav"][..],
            &["--raise-window", "code", "--raise-caption", "x"],
            &["--fkeys-watchdog", "1:2", "--fkeys-dir", "/s"],
        ] {
            let args = ["sopen", "--browser"]
                .into_iter()
                .chain(mode.iter().copied());
            assert!(Cli::try_parse_from(args).is_err(), "{mode:?}");
            // The mode alone parses.
            let args = std::iter::once("sopen").chain(mode.iter().copied());
            assert!(Cli::try_parse_from(args).is_ok(), "{mode:?}");
        }
        assert!(Cli::try_parse_from(["sopen", "--browser", "cut", "a", "1", "2"]).is_err());
        // What HOST's sopen is given: after `--`, even a subcommand's name or a leading `-` is
        // SOURCE, and so is an empty SOURCE (HOST's home).
        for source in ["cut", "config", "channel", "update", "-x.png", ""] {
            let cli = Cli::try_parse_from(["sopen", "--here", "--", source]).unwrap();
            assert!(cli.cmd.is_none(), "{source}");
            assert_eq!(cli.source.as_deref(), Some(source));
            assert!(cli.here);
        }
        let cli = Cli::try_parse_from(["sopen", "config", "target", "box"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Config { key: Some(ConfigKey::Target { host: Some(ref h), unset: false }) }) if h == "box"
        ));
        let cli = Cli::try_parse_from(["sopen", "config", "target", "--unset"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Config {
                key: Some(ConfigKey::Target {
                    host: None,
                    unset: true
                })
            })
        ));
        assert!(Cli::try_parse_from(["sopen", "config", "target"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "config", "target", "box", "--unset"]).is_err());
        let cli = Cli::try_parse_from(["sopen", "config"]).unwrap();
        assert!(matches!(cli.cmd, Some(Cmd::Config { key: None })));
        let cli = Cli::try_parse_from(["sopen", "config", "fkeys", "system"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Config { key: Some(ConfigKey::Fkeys { ref mode }) }) if mode == "system"
        ));
        assert!(Cli::try_parse_from(["sopen", "config", "fkeys", "media"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "config", "fkeys"]).is_err());
        // `sopen channel [stable|preview]`, `sopen update` (spec §4b).
        let cli = Cli::try_parse_from(["sopen", "channel"]).unwrap();
        assert!(matches!(cli.cmd, Some(Cmd::Channel { channel: None })));
        for word in ["stable", "preview"] {
            let cli = Cli::try_parse_from(["sopen", "channel", word]).unwrap();
            assert!(
                matches!(cli.cmd, Some(Cmd::Channel { channel: Some(ref c) }) if c == word),
                "{word}"
            );
        }
        assert!(Cli::try_parse_from(["sopen", "channel", "beta"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "channel", "stable", "preview"]).is_err());
        assert!(matches!(
            Cli::try_parse_from(["sopen", "update"]).unwrap().cmd,
            Some(Cmd::Update)
        ));
        assert!(Cli::try_parse_from(["sopen", "update", "now"]).is_err());
        // After a flag it is a SOURCE, as `config` is: the file `update` on box.
        let cli = Cli::try_parse_from(["sopen", "--target", "box", "update"]).unwrap();
        assert!(cli.cmd.is_none());
        assert_eq!(cli.source.as_deref(), Some("update"));
        // A file of that name is `./channel`.
        let cli = Cli::try_parse_from(["sopen", "./channel"]).unwrap();
        assert!(cli.cmd.is_none());
        assert_eq!(cli.source.as_deref(), Some("./channel"));
        // The watchdog child's hidden flags: both or neither, and nothing else.
        let cli =
            Cli::try_parse_from(["sopen", "--fkeys-watchdog", "1:2", "--fkeys-dir", "/s"]).unwrap();
        assert_eq!(cli.fkeys_watchdog.as_deref(), Some("1:2"));
        assert_eq!(cli.fkeys_dir.as_deref(), Some(Path::new("/s")));
        assert!(Cli::try_parse_from(["sopen", "--fkeys-watchdog", "1:2"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "--fkeys-dir", "/s", "a"]).is_err());
        assert!(Cli::try_parse_from([
            "sopen",
            "--fkeys-watchdog",
            "1:2",
            "--fkeys-dir",
            "/s",
            "a"
        ])
        .is_err());
        let cli = Cli::try_parse_from([
            "sopen",
            "cut",
            "box:/t.mp3",
            "1",
            "0:03",
            "--crop",
            "0,0,2,2",
        ])
        .unwrap();
        assert!(matches!(cli.cmd, Some(Cmd::Cut { ref end, .. }) if end == "0:03"));
        let cli =
            Cli::try_parse_from(["sopen", "stems", "box:/a.mp3", "--model", "/m.onnx"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Stems { ref target, model: Some(ref m), work_dir: None, wait_to_publish: false })
                if target == "box:/a.mp3" && m == Path::new("/m.onnx")
        ));
        // As the window starts its child (stems::spawn_child): SOURCE after `--`.
        let cli = Cli::try_parse_from([
            "sopen",
            "stems",
            "--work-dir",
            "/c/.exports/stems-1",
            "--wait-to-publish",
            "--",
            "-a.mp3",
        ])
        .unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Stems { ref target, work_dir: Some(_), wait_to_publish: true, .. })
                if target == "-a.mp3"
        ));
        assert!(Cli::try_parse_from(["sopen", "stems"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "stems", "a.mp3", "b.mp3"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "--target", "box", "stems", "a.mp3"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "--here", "stems", "a.mp3"]).is_err());
        // The child's two flags come together.
        assert!(Cli::try_parse_from(["sopen", "stems", "--work-dir", "/w", "a.mp3"]).is_err());
        assert!(Cli::try_parse_from(["sopen", "stems", "--wait-to-publish", "a.mp3"]).is_err());
        assert!(Cli::try_parse_from(["sopen"]).is_err());
    }

    /// `--app` / `--hex` with an address (09 §7): the usage line says where the address opens —
    /// the system browser with `--browser`, else an xtools window — shown without its secrets.
    #[test]
    fn an_address_is_not_a_file_said_by_where_it_opens() {
        let url = "http://me:pw@box/x?t=1";
        assert_eq!(
            address_not_a_file("--app", url, false),
            "--app opens a file; http://me:***@box/x?… is an address (it opens in an xtools window)"
        );
        assert_eq!(
            address_not_a_file("--hex", url, true),
            "--hex opens a file; http://me:***@box/x?… is an address (it opens in the system browser)"
        );
    }

    /// `--state-stdin` (10 §7.3, X2-host), hidden: as HOST's half of the switch is given it —
    /// with `--here` and `--gui`, a folder after `--` — and refused without either of them or
    /// beside a flag that opens something else.
    #[test]
    fn state_stdin_is_hosts_half_of_the_switch() {
        let given = [
            "sopen",
            "--here",
            "--gui",
            "--state-stdin",
            "--",
            "/srv/dir",
        ];
        let cli = Cli::try_parse_from(given).unwrap();
        assert!(cli.state_stdin && cli.here && cli.gui && !cli.tui);
        assert_eq!(cli.source.as_deref(), Some("/srv/dir"));
        for flags in [&["--here"][..], &["--gui"], &[]] {
            let args = ["sopen", "--state-stdin"]
                .into_iter()
                .chain(flags.iter().copied());
            assert!(
                Cli::try_parse_from(args.chain(["/d"])).is_err(),
                "{flags:?}"
            );
        }
        for other in [
            &["--tui"][..],
            &["--app", "X"],
            &["--hex"],
            &["--browser"],
            &["--hold-until-eof"],
            &["--target", "box"],
        ] {
            let args = ["sopen", "--here", "--gui", "--state-stdin"]
                .into_iter()
                .chain(other.iter().copied());
            assert!(
                Cli::try_parse_from(args.chain(["/d"])).is_err(),
                "{other:?}"
            );
        }
        assert!(!Cli::try_parse_from(["sopen", "a"]).unwrap().state_stdin);
        let help = Cli::command_for_test().render_long_help().to_string();
        assert!(!help.contains("state-stdin"), "hidden: {help}");
    }

    /// A folder, with no `--app` / `--hex`, opens in the browser (not the editor); with a
    /// display and no hook, a folder run is the browser window itself.
    #[test]
    fn a_folder_routes_to_the_browser_window() {
        assert_eq!(route(Kind::Directory), Route::Browser);
        assert_eq!(route(Kind::Text), Route::Text);
        for kind in [Kind::Image, Kind::Video, Kind::Audio] {
            assert_eq!(route(kind), Route::Window);
        }
        assert_eq!(route(Kind::Other), Route::Binary);
        // 06 §13 W8b: a remote image or medium a window shows (or a scripted run reads) opens
        // through a stream; a local one never, nor one fetched only to print its path.
        assert!(window_streams(true, false));
        assert!(!window_streams(true, true));
        assert!(!window_streams(false, false));
        assert!(!window_streams(false, true));
        let none = gui::Hooks::default();
        assert_eq!(folder_run(&none, true), FolderRun::Browser);
        assert_eq!(folder_run(&none, false), FolderRun::Editor);
        let list = gui::Hooks {
            list: true,
            ..Default::default()
        };
        assert_eq!(folder_run(&list, true), FolderRun::List);
        let list_git = gui::Hooks {
            list_git: true,
            ..Default::default()
        };
        assert_eq!(folder_run(&list_git, true), FolderRun::List);
        assert_eq!(folder_run(&list_git, false), FolderRun::List);
        let autosave = gui::Hooks {
            autosave: true,
            ..Default::default()
        };
        assert_eq!(folder_run(&autosave, true), FolderRun::Refuse);
        // A screenshot of a folder is the browser window (its receipt).
        let shot = gui::Hooks {
            screenshot: Some(PathBuf::from("shot.png")),
            ..Default::default()
        };
        assert_eq!(folder_run(&shot, true), FolderRun::Browser);
    }

    /// ER-1's routing (12 §11, E29; 10 §11 rows 5 and 6), row by row: a text file with input and
    /// output terminals and no hook that keeps the run windowless opens xtools with its editor —
    /// the window with a display, this terminal without — and above 256 MiB its viewer; input or
    /// output not a terminal, or `SOPEN_LIST`, `SOPEN_LIST=git`, `SOPEN_AUTOSAVE` or
    /// `SOPEN_AUTOEXPORT`, keeps 01 A2's editor route. A folder stays the browser, an image,
    /// video or audio its window, any other file the binary dialog.
    #[test]
    fn er1_text_route_by_terminals_display_size_and_hooks() {
        assert_eq!(route(Kind::Text), Route::Text);
        assert_eq!(route(Kind::Directory), Route::Browser);
        assert_eq!(route(Kind::Image), Route::Window);
        assert_eq!(route(Kind::Other), Route::Binary);
        let none = gui::Hooks::default();
        let limit = sopen::remote::HASH_CHECK_MAX;
        let edit = |tui| TextRun::Xtools { tui, edit: true };
        let view = |tui| TextRun::Xtools { tui, edit: false };
        // Input and output terminals: xtools with the editor, in the window or this terminal.
        assert_eq!(text_run(true, true, 5, &none), edit(false));
        assert_eq!(text_run(true, false, 5, &none), edit(true));
        // At the limit still the editor; past it the viewer, in both.
        assert_eq!(text_run(true, true, limit, &none), edit(false));
        assert_eq!(text_run(true, true, limit + 1, &none), view(false));
        assert_eq!(text_run(true, false, 300 << 20, &none), view(true));
        // Row 6: input or output not a terminal (a pipe, a `while read` loop, a launcher).
        for display in [true, false] {
            assert_eq!(text_run(false, display, 5, &none), TextRun::Editor);
            assert_eq!(text_run(false, display, 300 << 20, &none), TextRun::Editor);
        }
        // Row 6 too: a hook that keeps the run without a window, with terminals or not.
        let hooks = [
            gui::Hooks {
                list: true,
                ..Default::default()
            },
            gui::Hooks {
                list_git: true,
                ..Default::default()
            },
            gui::Hooks {
                autosave: true,
                ..Default::default()
            },
            gui::Hooks {
                autoexport: true,
                ..Default::default()
            },
        ];
        for hooks in &hooks {
            for (terminals, display) in [(true, true), (true, false), (false, true)] {
                assert_eq!(text_run(terminals, display, 5, hooks), TextRun::Editor);
            }
        }
        // A receipt's own hooks are no such hook: the window, its screenshot taken.
        let shot = gui::Hooks {
            screenshot: Some(PathBuf::from("shot.png")),
            ..Default::default()
        };
        assert_eq!(text_run(true, true, 5, &shot), edit(false));
        // The size rule of `--tui <file>`: text up to the limit edits; anything else views.
        assert!(edits(Kind::Text, limit) && !edits(Kind::Text, limit + 1));
        for kind in [Kind::Image, Kind::Video, Kind::Audio, Kind::Other] {
            assert!(!edits(kind, 5), "{kind:?}");
        }
    }

    /// 12 §11, E33: the entry a file SOURCE starts xtools on — text it edits gets `edit=NAME` and
    /// `exit=editor`, anything else `open=NAME` (10 T39) — unless `SOPEN_STATE` names its own.
    #[test]
    fn er1_a_file_starts_xtools_on_its_entry_unless_the_state_names_one() {
        let start = |state: &str, edit: bool| {
            let mut state = gui::State::parse(state).unwrap();
            file_start(&mut state, "notes.txt", edit, false);
            (state.open, state.edit, state.exit_editor)
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(start("", true), (None, some("notes.txt"), true));
        assert_eq!(start("", false), (some("notes.txt"), None, false));
        // The state's own entry stays; nothing ends xtools that the state did not ask to.
        assert_eq!(
            start("edit=other.txt", true),
            (None, some("other.txt"), false)
        );
        assert_eq!(
            start("open=other.txt", true),
            (some("other.txt"), None, false)
        );
        assert_eq!(
            start("edit=other.txt;exit=editor", true),
            (None, some("other.txt"), true)
        );
        // A viewer's start: `open=` unless the state names its own entry, either kind.
        assert_eq!(
            start("open=other.txt", false),
            (some("other.txt"), None, false)
        );
        assert_eq!(
            start("edit=other.txt", false),
            (None, some("other.txt"), false)
        );
    }

    /// ED-new (12 §11): a new file's start marks its `edit=` entry new; a state that names its own
    /// entry keeps it, never marked — its `edit=` of nothing is the error it was.
    #[test]
    fn ed_new_marks_the_starts_entry_only() {
        let start = |state: &str| {
            let mut state = gui::State::parse(state).unwrap();
            file_start(&mut state, "new.txt", true, true);
            (state.edit, state.exit_editor, state.edit_new)
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(start(""), (some("new.txt"), true, true));
        assert_eq!(start("edit=other.txt"), (some("other.txt"), false, false));
        assert_eq!(start("open=other.txt"), (None, false, false));
        assert!(
            !gui::State::parse("edit=new.txt;exit=editor")
                .unwrap()
                .edit_new
        );
    }

    /// ED-new (12 §11): a new text file starts xtools's editor only on xtools's run and with no
    /// entry of the state's own — 01 A2's route, or a `SOPEN_STATE` naming `open=` or `edit=`,
    /// keeps the error it was ([`new_text_starts`], both `run_open`'s and `run_tui`'s).
    #[test]
    fn ed_new_a_state_naming_its_own_entry_keeps_the_error() {
        let state = |text: &str| gui::State::parse(text).unwrap();
        let window = TextRun::Xtools {
            tui: false,
            edit: true,
        };
        let tui = TextRun::Xtools {
            tui: true,
            edit: true,
        };
        for run in [window, tui] {
            assert!(new_text_starts(run, &state("")), "{run:?}");
            assert!(new_text_starts(run, &state("at=3;tab=git")), "{run:?}");
            assert!(!new_text_starts(run, &state("open=other.txt")), "{run:?}");
            assert!(!new_text_starts(run, &state("edit=other.txt")), "{run:?}");
        }
        assert!(!new_text_starts(TextRun::Editor, &state("")));
    }

    /// ED-new (12 §11, E47): which SOURCE that names nothing is a new text file ([`new_text`]) —
    /// one row per condition: here, not `host:path`; nothing at it, not a link that names nothing
    /// nor a file that is there; no `/` at its end; a folder that is one; a name an empty file
    /// would be text by (`.txt`, no extension), not `.png`; neither `--app` nor `--hex`. Its path
    /// is the folder's real path and the name.
    #[test]
    fn ed_new_which_missing_path_is_a_new_text_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let at = |rel: &str| root.join(rel).to_str().unwrap().to_string();
        std::fs::create_dir(root.join("dir")).unwrap();
        std::fs::write(root.join("dir/there.txt"), "x").unwrap();
        std::fs::write(root.join("plain"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("dir/nowhere.txt"), root.join("dir/dangling.txt"))
            .unwrap();
        std::os::unix::fs::symlink(root.join("dir"), root.join("linked")).unwrap();
        let new = |path: &str, given: bool| new_text(&target::parse(path).unwrap(), given);
        // Here, nothing at it, in a folder, named as text: its path.
        assert_eq!(new(&at("dir/new.txt"), false), Some(at("dir/new.txt")));
        assert_eq!(new(&at("dir/Makefile"), false), Some(at("dir/Makefile")));
        // The folder's real path: through a link to it.
        assert_eq!(new(&at("linked/new.txt"), false), Some(at("dir/new.txt")));
        // `host:path`: no remote create.
        assert_eq!(new("box:/tmp/new.txt", false), None);
        // Something there: a file, or a link that names nothing.
        assert_eq!(new(&at("dir/there.txt"), false), None);
        assert_eq!(new(&at("dir/dangling.txt"), false), None);
        // A path ending in `/`.
        assert_eq!(new(&at("dir/new.txt/"), false), None);
        // The folder missing, or a file.
        assert_eq!(new(&at("missing/new.txt"), false), None);
        assert_eq!(new(&at("plain/new.txt"), false), None);
        // A name an empty file would not be text by.
        assert_eq!(new(&at("dir/new.png"), false), None);
        // `--app` or `--hex` given.
        assert_eq!(new(&at("dir/new.txt"), true), None);
    }

    /// X2-gui, until XF: a forward passes `--gui` only when the owner gave it ([`AUTO_GUI`] off);
    /// `--app` never. XF's automatic rule is tested as it stands: the kinds a sender sees
    /// ([`seen_kind`]: a local SOURCE by its stat and bytes, a remote one by its name only) and
    /// which of them, in a window run, bring `--gui` ([`auto_gui`]).
    #[test]
    fn a_forward_passes_gui_when_given_and_xf_has_the_rule_by_kind() {
        let tmp = tempfile::tempdir().unwrap();
        let at = |name: &str| tmp.path().join(name).to_str().unwrap().to_string();
        std::fs::create_dir(tmp.path().join("dir")).unwrap();
        std::fs::write(tmp.path().join("a.png"), b"").unwrap();
        std::fs::write(tmp.path().join("a.mp3"), b"").unwrap();
        std::fs::write(tmp.path().join("blob"), [0u8, 1, 2, 0]).unwrap();
        std::fs::write(tmp.path().join("notes.txt"), "text\n").unwrap();
        std::fs::write(tmp.path().join("plain"), "text by its bytes\n").unwrap();

        // Until XF: the owner's `--gui` alone, never with `--app`.
        let never = || -> bool { panic!("the automatic rule was asked") };
        assert!(forward_gui(true, false, never));
        assert!(!forward_gui(true, true, never));
        assert!(!forward_gui(false, true, never));
        // XF turns the automatic one on (`AUTO_GUI`), with its docs: then this line changes.
        assert!(
            !forward_gui(false, false, || true),
            "automatic --gui before XF"
        );

        let seen = |source: &str| seen_kind(source);
        assert_eq!(seen(&at("dir")), Some(Kind::Directory));
        assert_eq!(seen(&at("a.png")), Some(Kind::Image));
        assert_eq!(seen(&at("a.mp3")), Some(Kind::Audio));
        assert_eq!(seen(&at("blob")), Some(Kind::Other));
        assert_eq!(seen(&at("notes.txt")), Some(Kind::Text));
        assert_eq!(seen(&at("plain")), Some(Kind::Text));
        assert_eq!(seen(&at("missing")), None);
        assert_eq!(seen("/dev/null"), None, "a special file is not read");
        assert_eq!(seen("box:/srv/a.mp4"), Some(Kind::Video));
        assert_eq!(seen("me@box:rel/a.txt"), Some(Kind::Text));
        assert_eq!(seen("box:/srv/data"), None);
        assert_eq!(seen("box:/srv/archive.zip"), None);
        assert_eq!(seen("box:"), None);

        // XF's rule: the kinds that open in a window, and `--hex`; not text, not a kind unseen.
        let never = || -> Option<Kind> { panic!("the kind was looked at") };
        let none = gui::Hooks::default();
        let window = Some(&none);
        let passes = |source: &str| auto_gui(false, window, || seen_kind(source));
        for window in ["dir", "a.png", "a.mp3", "blob"] {
            assert!(passes(&at(window)), "{window}");
        }
        assert!(passes("box:/srv/a.mp4"));
        for no in [at("notes.txt"), at("plain"), "box:/srv/data".to_string()] {
            assert!(!passes(&no), "{no}");
        }
        assert!(auto_gui(true, window, never));

        // A run the hooks keep without a window gets none (2026-11-26).
        let image = || Some(Kind::Image);
        let binary = || Some(Kind::Other);
        for windowless in [
            gui::Hooks {
                list: true,
                ..Default::default()
            },
            gui::Hooks {
                list_git: true,
                ..Default::default()
            },
            gui::Hooks {
                autosave: true,
                ..Default::default()
            },
            gui::Hooks {
                autoexport: true,
                ..Default::default()
            },
        ] {
            let hooks = Some(&windowless);
            assert!(!auto_gui(false, hooks, image), "{windowless:?}");
            assert!(!auto_gui(true, hooks, never), "{windowless:?}");
        }
        // The binary dialog: answered without a window by save and cancel, with one by hex;
        // `--hex` is the hex window whatever the answer; an image has no dialog to answer.
        let answered = |choice| gui::Hooks {
            choice: Some(choice),
            ..Default::default()
        };
        for choice in [gui::Choice::Save, gui::Choice::Cancel] {
            let hooks = answered(choice);
            assert!(!auto_gui(false, Some(&hooks), binary));
            assert!(auto_gui(true, Some(&hooks), never));
            assert!(auto_gui(false, Some(&hooks), image));
        }
        assert!(auto_gui(false, Some(&answered(gui::Choice::Hex)), binary));
        // A screenshot is a window; hooks this side cannot read bring none (HOST says why).
        let shot = gui::Hooks {
            screenshot: Some(PathBuf::from("/tmp/shot.png")),
            ..Default::default()
        };
        assert!(auto_gui(false, Some(&shot), image));
        assert!(!auto_gui(false, None, image));
        assert!(!auto_gui(true, None, never));
    }

    /// `--gui` with the window here (10 §11 row 2): with no display, §7.1's line, exit 1 (not a
    /// usage error); with one, today's window.
    #[test]
    fn gui_with_no_display_here_is_its_line_and_exit_1() {
        window_here(true).unwrap();
        let e = window_here(false).unwrap_err();
        assert_eq!(
            e.to_string(),
            "no display here — sopen config target <host>, or --target, opens the window on \
             another machine"
        );
        assert!(!e.chain().any(|c| c.is::<Usage>() || c.is::<Refused>()));
        assert_eq!(exit(Err(e)), ExitCode::from(EXIT_ERROR));
    }

    /// The browser's start names an IPv6 host unbracketed for ssh (`destination`) and bracketed
    /// for what it prints (`label`), and carries sopen's state folder, where the ssh master's
    /// socket is; on this machine it names no host.
    #[test]
    fn the_browser_start_carries_the_ssh_destination_and_the_state_dir() {
        let Target::Remote(spec) = target::parse("me@[::1]:/x").unwrap() else {
            panic!("a remote target")
        };
        let dirs = Dirs {
            cache: PathBuf::from("/c"),
            state: PathBuf::from("/s"),
        };
        let connect: gui::browser::Connect =
            std::sync::Arc::new(|| Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>));
        let launch: gui::browser::Launch =
            std::sync::Arc::new(|_: &str, _: bool| Ok(String::new()));
        let start = browser_start(
            Box::new(LocalFs::new()),
            connect.clone(),
            launch.clone(),
            Some(&spec),
            "/x",
            &dirs,
        );
        assert_eq!(start.destination.as_deref(), Some("me@::1"));
        assert_eq!(start.label.as_deref(), Some("me@[::1]"));
        assert_eq!((start.abs.as_str(), &start.cache), ("/x", &dirs.cache));
        assert_eq!(start.state_dir, dirs.state);
        let start = browser_start(Box::new(LocalFs::new()), connect, launch, None, "/x", &dirs);
        assert_eq!((start.label, start.destination), (None, None));
        assert_eq!(start.state_dir, dirs.state);
    }

    /// M40-esc: the browser a window of its own on a local file turns into on its last Esc is
    /// made on the folder asked for, on this machine. (A remote file's connects to its host, by
    /// `SftpRemote::connect` as the start of `sopen host:path` does; `here` — a file dropped from
    /// this machine — makes this machine's.)
    #[test]
    fn a_windows_folder_is_made_where_its_file_is() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = Dirs {
            cache: tmp.path().join("c"),
            state: tmp.path().join("s"),
        };
        let folder = folder_for(&Place::Local(LocalFs::new()), &dirs);
        for here in [true, false] {
            let start = folder("/x", here).unwrap();
            assert_eq!((start.abs.as_str(), start.label), ("/x", None));
            assert_eq!(start.state_dir, dirs.state);
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(human(999), "999 B");
        assert_eq!(human(1_500_000), "1.5 MB");
    }

    /// `<tmp>/a.txt` holding `body`, fetched into the cache under `<tmp>/cache` (claimed for
    /// as long as the returned claim lives) and edited to `edit`.
    fn edited_copy(tmp: &Path, body: &str, edit: &str) -> (PathBuf, cache::Claim, Stat) {
        let target = tmp.join("a.txt");
        std::fs::write(&target, body).unwrap();
        let dirs = Dirs {
            cache: tmp.join("cache"),
            state: tmp.join("state"),
        };
        let abs = target.to_str().unwrap();
        let mut place = Place::Local(LocalFs::new());
        let Fetched { claim, at, .. } =
            fetch_to_cache(&mut place, abs, &dirs, &mut Record::default()).unwrap();
        std::fs::write(&claim.local, edit).unwrap();
        (target, claim, at)
    }

    fn conflict_copies(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(".conflict-"))
            .collect()
    }

    /// Two sessions on one file never share its cached copy: while the first one's app or
    /// editor works on the copy, the second fetches into a copy of its own (and says so); the
    /// first one's copy is neither replaced nor moved aside.
    #[test]
    fn a_second_session_gets_its_own_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("a.txt");
        std::fs::write(&target, "v1").unwrap();
        let abs = target.to_str().unwrap();
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let mut rec = Record::default();
        let one = fetch_to_cache(&mut place, abs, &dirs, &mut rec).unwrap();
        let first = one.claim.local.clone();
        std::fs::write(&first, "the first session's edit in progress").unwrap();
        let two = fetch_to_cache(&mut place, abs, &dirs, &mut rec).unwrap();
        let second = two.claim.local.clone();
        assert_ne!(second, first);
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "the first session's edit in progress"
        );
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "v1");
        assert!(conflict_copies(first.parent().unwrap()).is_empty());
        // Its own copy lives outside the mirror, under `<cache>/.sessions`.
        let mirrored = first.strip_prefix(&dirs.cache).unwrap();
        let name = second.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            second.parent().unwrap(),
            dirs.cache
                .join(".sessions")
                .join(mirrored.parent().unwrap())
        );
        assert!(
            name.starts_with("a.txt.") && name.ends_with(".txt"),
            "{name}"
        );
        let note = two.claim.note.as_deref().unwrap();
        assert!(note.starts_with("another sopen session has"), "{note}");
        assert!(one.claim.note.is_none());
        // The lock lasts as long as the session: once the first one ends, the copy is free
        // again (its unsaved edit is moved aside by the next fetch, as before).
        drop(one);
        let three = fetch_to_cache(&mut place, abs, &dirs, &mut rec).unwrap();
        assert_eq!(three.claim.local, first);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "v1");
        let kept = conflict_copies(first.parent().unwrap());
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            std::fs::read_to_string(&kept[0]).unwrap(),
            "the first session's edit in progress"
        );
        assert_eq!(
            three.notices,
            [format!(
                "the previous copy had unsaved edits; kept them at {}",
                kept[0].display()
            )]
        );
    }

    /// The cache mirrors remote paths, so a remote file may be named like anything sopen keeps
    /// about a copy (here: the old in-tree record and lock names). Such a file is just another
    /// copy: fetching it replaces neither its sibling's record nor its lock.
    #[test]
    fn a_remote_file_named_like_sopen_bookkeeping_is_just_another_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("remote");
        std::fs::create_dir(&remote).unwrap();
        let named = [
            ("a.txt", "v1"),
            (".a.txt.sopen-baseline", "a remote file 1"),
            (".a.txt.sopen-lock", "a remote file 2"),
        ];
        for (name, body) in named {
            std::fs::write(remote.join(name), body).unwrap();
        }
        let abs = |name: &str| remote.join(name).to_str().unwrap().to_string();
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let mut rec = Record::default();
        let mut fetch =
            |name: &str| fetch_to_cache(&mut place, &abs(name), &dirs, &mut rec).unwrap();
        let one = fetch("a.txt");
        let two = fetch(".a.txt.sopen-baseline");
        let three = fetch(".a.txt.sopen-lock");
        assert_eq!(
            std::fs::read_to_string(&two.claim.local).unwrap(),
            "a remote file 1"
        );
        assert_eq!(
            std::fs::read_to_string(&three.claim.local).unwrap(),
            "a remote file 2"
        );
        // a.txt's lock still holds: another session on it gets a copy of its own.
        let four = fetch("a.txt");
        assert_ne!(four.claim.local, one.claim.local, "the lock was replaced");
        // a.txt's record still says what its copy holds: once its sessions end, the next fetch
        // finds nothing unsaved to move aside.
        let first = one.claim.local.clone();
        drop((one, four));
        let five = fetch("a.txt");
        assert_eq!(five.claim.local, first);
        assert!(
            five.notices.is_empty(),
            "the record was replaced: {:?}",
            five.notices
        );
    }

    /// A save that lands is what the copy holds from then on: the next fetch finds nothing
    /// unsaved to move aside.
    #[test]
    fn a_saved_copy_is_recorded_so_the_next_fetch_keeps_nothing_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, copy, at) = edited_copy(tmp.path(), "v1", "my edit");
        let abs = target.to_str().unwrap();
        upload_back(
            &mut LocalFs::new(),
            "box:/a.txt",
            &copy,
            abs,
            &at,
            &mut Record::default(),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "my edit");
        drop(copy);
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let again = fetch_to_cache(&mut place, abs, &dirs, &mut Record::default()).unwrap();
        assert!(again.notices.is_empty(), "{:?}", again.notices);
        assert_eq!(
            std::fs::read_to_string(&again.claim.local).unwrap(),
            "my edit"
        );
    }

    /// A copy edited outside a session (or by one that ended without saving) is moved aside by
    /// the next fetch, not overwritten, and the fetch says where it went.
    #[test]
    fn a_fetch_keeps_unsaved_edits_of_the_previous_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, copy, _) = edited_copy(tmp.path(), "v1", "unsaved edit");
        let abs = target.to_str().unwrap().to_string();
        drop(copy);
        std::fs::write(&target, "v2").unwrap();
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let again = fetch_to_cache(&mut place, &abs, &dirs, &mut Record::default()).unwrap();
        assert_eq!(std::fs::read_to_string(&again.claim.local).unwrap(), "v2");
        let kept = conflict_copies(again.claim.local.parent().unwrap());
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), "unsaved edit");
        assert!(
            again.notices[0].ends_with(&*kept[0].to_string_lossy()),
            "{:?}",
            again.notices
        );
    }

    #[test]
    fn a_remote_file_named_like_a_session_copy_is_just_another_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("remote");
        std::fs::create_dir(&remote).unwrap();
        std::fs::write(remote.join("a.txt"), "v1").unwrap();
        std::fs::write(remote.join("a.session-1a2b3c4d.txt"), "a remote file").unwrap();
        let abs = |name: &str| remote.join(name).to_str().unwrap().to_string();
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let mut fetch =
            |name: &str| fetch_to_cache(&mut place, &abs(name), &dirs, &mut Record::default());
        let alike = fetch("a.session-1a2b3c4d.txt").unwrap();
        let alike_copy = alike.claim.local.clone();
        std::fs::write(&alike_copy, "my unsaved edit of it").unwrap();
        drop(alike);
        // Sessions on a.txt come and go, sharing its copy and getting their own.
        let one = fetch("a.txt").unwrap();
        let two = fetch("a.txt").unwrap();
        drop((one, two));
        let three = fetch("a.txt").unwrap();
        drop(three);
        assert_eq!(
            std::fs::read_to_string(&alike_copy).unwrap(),
            "my unsaved edit of it",
            "another file's copy was moved or removed"
        );
    }

    /// What the notice claims matches what sopen knows: a copy that differs from its record
    /// "had unsaved edits"; a copy with no record (its fetch was never recorded) is only kept in
    /// case it holds edits.
    #[test]
    fn a_kept_copy_is_described_by_what_is_known_about_it() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("a.txt");
        std::fs::write(&target, "v1").unwrap();
        let abs = target.to_str().unwrap().to_string();
        let dirs = Dirs {
            cache: tmp.path().join("cache"),
            state: tmp.path().join("state"),
        };
        let mut place = Place::Local(LocalFs::new());
        let mut fetch = || fetch_to_cache(&mut place, &abs, &dirs, &mut Record::default()).unwrap();

        let one = fetch();
        let copy = one.claim.local.clone();
        std::fs::write(&copy, "an edit").unwrap();
        drop(one);
        let two = fetch();
        let kept = conflict_copies(copy.parent().unwrap());
        assert_eq!(
            two.notices,
            [format!(
                "the previous copy had unsaved edits; kept them at {}",
                kept[0].display()
            )]
        );
        drop(two);

        // No record of what was fetched (as if never recorded): only "in case".
        let record = dirs
            .cache
            .join(".meta/record")
            .join(copy.strip_prefix(&dirs.cache).unwrap());
        std::fs::remove_file(&record).unwrap();
        let three = fetch();
        let kept: Vec<_> = conflict_copies(copy.parent().unwrap())
            .into_iter()
            .filter(|k| !kept.contains(k))
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            three.notices,
            [format!(
                "no record of what was fetched for {}; kept it at {} in case it holds edits",
                copy.display(),
                kept[0].display()
            )]
        );
    }

    #[test]
    fn w8_a_conflict_keeps_the_edit_aside_and_exits_3() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, copy, at) = edited_copy(tmp.path(), "v1", "my edit");
        let local = copy.local.clone();
        std::fs::write(&target, "v2, someone else").unwrap();
        let mut rec = Record::default();
        let err = upload_back(
            &mut LocalFs::new(),
            "box:/a.txt",
            &copy,
            target.to_str().unwrap(),
            &at,
            &mut rec,
        )
        .unwrap_err();
        assert!(err.chain().any(|c| c.is::<Refused>()));
        assert!(rec.conflict);
        let kept = conflict_copies(local.parent().unwrap());
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), "my edit");
        assert!(
            err.to_string().contains(&kept[0].display().to_string()),
            "{err}"
        );
        assert!(!local.exists(), "the next fetch has nothing to overwrite");
    }

    #[test]
    fn w8_any_failed_upload_keeps_the_edit_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, copy, at) = edited_copy(tmp.path(), "v1", "my edit");
        let local = copy.local.clone();
        // The remote directory refuses new files (unless running as root, which ignores modes).
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if std::fs::metadata(&local).unwrap().uid() == 0 {
            eprintln!("skipping: root ignores directory permissions");
            return;
        }
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut rec = Record::default();
        let result = upload_back(
            &mut LocalFs::new(),
            "box:/a.txt",
            &copy,
            target.to_str().unwrap(),
            &at,
            &mut rec,
        );
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = result.unwrap_err();
        assert!(
            !err.chain().any(|c| c.is::<Refused>()),
            "a failure, not a conflict"
        );
        let msg = format!("{err:#}");
        assert!(msg.contains("was not replaced"), "{msg}");
        let kept = conflict_copies(local.parent().unwrap());
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), "my edit");
        assert!(msg.contains(&kept[0].display().to_string()), "{msg}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "v1");
    }

    #[test]
    fn w8_failure_wording() {
        let keep = Path::new("/c/a.txt.conflict-x");
        // As write_atomic reports a rename that landed but whose reply was lost.
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("a.txt");
        std::fs::write(&target, "v1").unwrap();
        let local = tmp.path().join("cache/a.txt");
        let at = LocalFs::new()
            .fetch(target.to_str().unwrap(), &local, &mut |_, _| {})
            .unwrap();
        std::fs::write(&local, "edit").unwrap();
        let e = LostRenameReply(LocalFs::new())
            .write_atomic(&local, target.to_str().unwrap(), at.fingerprint())
            .unwrap_err();
        let line = failed_upload(&e, keep);
        let want = format!(
            "outcome unknown — check {}; your copy is at /c/a.txt.conflict-x (cause: ",
            target.display()
        );
        assert!(line.contains(&want), "{line}");
        assert!(line.contains("connection closed"), "{line}");
        assert!(!line.contains("not replaced"), "{line}");
        let plain = failed_upload(&anyhow::anyhow!("disk full"), keep);
        assert_eq!(plain, "disk full; your copy is at /c/a.txt.conflict-x");
    }

    /// LocalFs whose rename lands but whose reply is lost.
    struct LostRenameReply(LocalFs);

    impl RemoteFs for LostRenameReply {
        fn stat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
            self.0.stat_opt(path)
        }
        fn lstat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
            self.0.lstat_opt(path)
        }
        fn realpath(&mut self, path: &str) -> Result<String> {
            self.0.realpath(path)
        }
        fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
            self.0.read_head(path, max)
        }
        fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
            self.0.list_dir(path)
        }
        fn list_entries(&mut self, path: &str) -> Result<Vec<remote::Entry>> {
            self.0.list_entries(path)
        }
        fn read_to(
            &mut self,
            path: &str,
            out: &mut dyn Write,
            progress: &mut dyn FnMut(u64),
        ) -> Result<u64> {
            self.0.read_to(path, out, progress)
        }
        fn create_from(
            &mut self,
            local: &Path,
            path: &str,
            like: Option<remote::Like>,
        ) -> std::result::Result<remote::Uploaded, remote::CreateError> {
            self.0.create_from(local, path, like)
        }
        fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
            self.0.set_mode(path, mode)
        }
        fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
            self.0.rename_over(from, to)?;
            Err(remote::unknown(
                "rename: connection closed before the reply",
            ))
        }
        fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
            self.0.link_new(from, to)
        }
        fn remove(&mut self, path: &str) -> Result<()> {
            self.0.remove(path)
        }
    }

    #[test]
    fn w8_editor_failure_keeps_an_edited_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let (_, copy, at) = edited_copy(tmp.path(), "v1", "half-done edit");
        let err = keep_edits(&copy.local, &at, anyhow::anyhow!("vi exited with 1"));
        let kept = conflict_copies(copy.local.parent().unwrap());
        assert_eq!(kept.len(), 1);
        assert!(err.to_string().contains("your edited copy is at"), "{err}");

        // An untouched copy stays where it is; there is nothing to keep.
        drop(copy);
        let (_, copy, at) = edited_copy(tmp.path(), "v1", "v1");
        let err = keep_edits(&copy.local, &at, anyhow::anyhow!("vi exited with 1"));
        assert_eq!(err.to_string(), "vi exited with 1");
        assert!(copy.local.exists());
    }

    impl Cli {
        fn command_for_test() -> clap::Command {
            <Cli as clap::CommandFactory>::command()
        }
    }
}
