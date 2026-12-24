use std::collections::HashSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use photorig_core::channel;
use photorig_state::{StateDatabase, StateError};
use photorig_transfer::{
    AuthMethod, Credential, DestinationPreset, IfExists, JobId, KeyPassphrase, PresetFile,
    Protocol, QueueOptions, ResolvedDestination, TransferError, UploadEvent, UploadJob,
    UploadQueue, fresh_preset_id, ftps_certificate_fingerprint, keychain,
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(value_name = "FILE", help = "Files to upload")]
    files: Vec<PathBuf>,
    #[arg(
        short,
        long,
        value_name = "URL",
        help = "Destination, e.g. sftp://user@host:22/incoming"
    )]
    to: Option<String>,
    #[arg(short, long, value_name = "NAME", help = "A saved destination preset")]
    preset: Option<String>,
    #[arg(
        long,
        value_name = "PASSWORD",
        help = "Password for --to when the URL has none; presets keep theirs in the OS keychain"
    )]
    password: Option<String>,
    #[arg(long, value_name = "KEY", help = "Private key file for SFTP --to")]
    key_file: Option<PathBuf>,
    #[arg(
        long,
        value_name = "N",
        help = "Parallel uploads per destination (default 2)"
    )]
    parallel: Option<usize>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    #[command(about = "Manage destination presets")]
    Presets {
        #[command(subcommand)]
        action: PresetsCommand,
    },
}

#[derive(clap::Subcommand)]
enum PresetsCommand {
    #[command(about = "List saved destination presets")]
    List,
    #[command(about = "Add or update a preset; the password is stored in the OS keychain")]
    Add {
        #[arg(required = true, help = "Preset name")]
        name: String,
        #[arg(value_enum, required = true, help = "ftp, ftps or sftp")]
        protocol: ProtocolArg,
        #[arg(required = true, help = "Server host")]
        host: String,
        #[arg(
            long,
            value_name = "PORT",
            help = "Default: the protocol's standard port"
        )]
        port: Option<u16>,
        #[arg(required = true, help = "User name on the server")]
        user: String,
        #[arg(
            long,
            value_name = "DIR",
            default_value = "",
            help = "Remote directory, created if missing; {variables} allowed"
        )]
        remote_directory: String,
        #[arg(long, help = "Use active instead of passive data connections")]
        active: bool,
        #[arg(
            long,
            value_name = "KEY",
            help = "Private key file (SFTP only) instead of a password"
        )]
        key_file: Option<PathBuf>,
    },
    #[command(about = "Remove a preset and delete its keychain password")]
    Remove {
        #[arg(required = true, help = "Preset name")]
        name: String,
    },
    #[command(about = "Fetch an FTPS preset's certificate fingerprint and pin it")]
    Trust {
        #[arg(required = true, help = "Preset name")]
        name: String,
    },
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum ProtocolArg {
    Ftp,
    Ftps,
    Sftp,
}

impl ProtocolArg {
    fn protocol(self) -> Protocol {
        match self {
            Self::Ftp => Protocol::Ftp,
            Self::Ftps => Protocol::Ftps,
            Self::Sftp => Protocol::Sftp,
        }
    }
}

// Where earlier versions kept the presets and the trusted host keys.
const OLD_PRESETS_FILE: &str = "upload-presets.toml";
const OLD_KNOWN_HOSTS_FILE: &str = "known_hosts";

pub fn run(arguments: Args) -> Result<()> {
    match arguments.command {
        Some(Command::Presets { action }) => run_preset_command(action),
        None => run_upload(arguments),
    }
}

fn run_upload(arguments: Args) -> Result<()> {
    if arguments.files.is_empty() {
        bail!("no files given: `cull upload <files>… --to <url> | --preset <name>`");
    }
    let destination = resolve_destination(&arguments)?;
    let total_jobs = arguments.files.len();
    let (events, event_receiver) = mpsc::channel();
    let options = QueueOptions {
        parallel_uploads_per_destination: arguments.parallel.unwrap_or(2),
        trusted_host_keys: photorig_state::default_path().map(|database| {
            photorig_state::trusted_host_keys(database, old_file(OLD_KNOWN_HOSTS_FILE))
        }),
        ..QueueOptions::default()
    };
    let queue = UploadQueue::start_with(events, options);
    for file in &arguments.files {
        queue.enqueue(UploadJob {
            local_path: file.clone(),
            destination: destination.clone(),
            remote_file_name: None,
            if_exists: IfExists::default(),
        });
    }
    let failed_jobs = print_events_until_settled(&event_receiver, total_jobs)?;
    queue.shutdown();
    if failed_jobs > 0 {
        bail!("{failed_jobs} of {total_jobs} uploads failed");
    }
    Ok(())
}

fn resolve_destination(arguments: &Args) -> Result<ResolvedDestination> {
    match (&arguments.to, &arguments.preset) {
        (Some(_), Some(_)) => bail!("choose either --to or --preset, not both"),
        (Some(url), None) => {
            ResolvedDestination::from_url(url, || credential_from_arguments(arguments))
                .with_context(|| format!("parsing destination {url:?}"))
        }
        (None, Some(name)) => resolve_preset(name),
        (None, None) => bail!("give a destination with --to <url> or --preset <name>"),
    }
}

fn credential_from_arguments(arguments: &Args) -> std::result::Result<Credential, TransferError> {
    if let Some(password) = &arguments.password {
        return Ok(Credential::Password(password.clone().into()));
    }
    if let Some(key_file) = &arguments.key_file {
        return Ok(Credential::KeyFile {
            path: key_file.clone(),
            passphrase: KeyPassphrase::NotGiven,
        });
    }
    match rpassword::prompt_password(format!(
        "Password for {}: ",
        arguments.to.clone().unwrap_or_default()
    )) {
        Ok(password) => Ok(Credential::Password(password.into())),
        Err(failure) => Err(TransferError::CredentialUnresolved {
            message: format!("cannot read a password from the terminal: {failure}"),
        }),
    }
}

fn resolve_preset(name: &str) -> Result<ResolvedDestination> {
    let SavedPresets { saved, .. } = open_saved_presets()?;
    let preset = saved
        .find(name)
        .ok_or_else(|| anyhow!(TransferError::PresetNotFound { name: name.into() }))?;
    preset
        .resolve()
        .with_context(|| format!("resolving preset {name:?}"))
}

fn print_events_until_settled(events: &Receiver<UploadEvent>, total_jobs: usize) -> Result<usize> {
    let mut settled: HashSet<JobId> = HashSet::new();
    let mut failed_jobs = 0;
    let mut progress_line_pending = false;
    while settled.len() < total_jobs {
        let event = events
            .recv()
            .context("the upload queue stopped sending events")?;
        match event {
            UploadEvent::Queued { file_name, .. } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                println!("queued   {file_name}");
            }
            UploadEvent::Started { file_name, .. } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                println!("start    {file_name}");
            }
            UploadEvent::Progress {
                bytes_sent,
                bytes_total,
                ..
            } => {
                let percent = percent_of(bytes_sent, bytes_total);
                print!(
                    "\rprogress {percent:>3}%  {} / {}",
                    format_bytes(bytes_sent),
                    format_bytes(bytes_total)
                );
                std::io::stdout().flush().ok();
                progress_line_pending = true;
            }
            UploadEvent::Retrying {
                file_name,
                attempt,
                delay,
                ..
            } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                println!("retry    {file_name} (attempt {attempt}, waiting {delay:?})");
            }
            UploadEvent::Waiting {
                file_name, reason, ..
            } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                println!("waiting  {file_name}: {reason}");
            }
            UploadEvent::Succeeded { job, file_name, .. } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                settled.insert(job);
                println!("done     {file_name}");
            }
            UploadEvent::Failed {
                job,
                file_name,
                reason,
                ..
            } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                settled.insert(job);
                failed_jobs += 1;
                println!("failed   {file_name}: {reason}");
            }
            UploadEvent::Skipped { job, file_name } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                settled.insert(job);
                println!("skipped  {file_name}");
            }
            UploadEvent::Canceled { job, file_name } => {
                end_progress_line(progress_line_pending);
                progress_line_pending = false;
                settled.insert(job);
                println!("canceled {file_name}");
            }
        }
    }
    end_progress_line(progress_line_pending);
    Ok(failed_jobs)
}

fn end_progress_line(progress_line_pending: bool) {
    if progress_line_pending {
        println!();
    }
}

fn percent_of(bytes_sent: u64, bytes_total: u64) -> u64 {
    if bytes_total == 0 {
        return 100;
    }
    bytes_sent * 100 / bytes_total
}

fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{bytes} B")
    }
}

fn run_preset_command(command: PresetsCommand) -> Result<()> {
    match command {
        PresetsCommand::List => list_presets(),
        PresetsCommand::Add {
            name,
            protocol,
            host,
            port,
            user,
            remote_directory,
            active,
            key_file,
        } => {
            let auth = match &key_file {
                Some(path) => AuthMethod::KeyFile {
                    path: path.display().to_string(),
                },
                None => AuthMethod::Password,
            };
            let preset = DestinationPreset {
                id: String::new(),
                name: name.clone(),
                protocol: protocol.protocol(),
                host,
                port,
                user,
                remote_directory,
                passive_mode: !active,
                auto_send_tagged: false,
                include_xmp_sidecar: false,
                default_destination: false,
                auth,
                pinned_certificate: None,
            };
            add_preset(&name, preset)
        }
        PresetsCommand::Remove { name } => remove_preset(&name),
        PresetsCommand::Trust { name } => trust_preset(&name),
    }
}

struct SavedPresets {
    database_path: PathBuf,
    database: StateDatabase,
    saved: PresetFile,
}

fn open_saved_presets() -> Result<SavedPresets> {
    let database_path =
        photorig_state::default_path().context("cannot find the user data directory")?;
    let opened = photorig_state::open_or_start_over(&database_path)?;
    if let Some(kept) = opened.damaged_one_kept_as {
        eprintln!(
            "warning: the saved state was damaged and was kept as {}; saved presets and trusted \
             servers are not restored",
            kept.display()
        );
    }
    let mut database = opened.database;
    let old_presets = old_file(OLD_PRESETS_FILE);
    for not_moved in database.import_destinations(old_presets.as_deref())? {
        eprintln!(
            "warning: the password of preset {} was not moved: {}",
            not_moved.destination, not_moved.failure
        );
    }
    // A file that cannot be read is left for the connection that needs it to report.
    database
        .import_known_hosts(old_file(OLD_KNOWN_HOSTS_FILE).as_deref())
        .ok();
    let rows = database.destinations()?;
    let saved = PresetFile {
        presets: rows.into_iter().map(|row| row.preset).collect(),
    };
    Ok(SavedPresets {
        database_path,
        database,
        saved,
    })
}

fn old_file(name: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|config| config.join(channel::current_data_folder()).join(name))
}

fn list_presets() -> Result<()> {
    let SavedPresets {
        database_path,
        saved,
        ..
    } = open_saved_presets()?;
    if saved.presets.is_empty() {
        println!("no presets in {}", database_path.display());
        return Ok(());
    }
    for preset in &saved.presets {
        let resolved = preset
            .resolve()
            .with_context(|| format!("preset {:?} is incomplete", preset.name))?;
        let auth = match &preset.auth {
            AuthMethod::Password => "keychain".into(),
            AuthMethod::KeyFile { path } => path.clone(),
            AuthMethod::SshAgent => "ssh-agent".into(),
        };
        let pin = if preset.pinned_certificate.is_some() {
            " pinned"
        } else {
            ""
        };
        let remote_directory = if resolved.remote_directory.is_empty() {
            "(login directory)".to_string()
        } else {
            resolved.remote_directory.clone()
        };
        println!(
            "{:<16} {:<5} {}@{}:{}  {}  {}{}",
            preset.name,
            protocol_label(resolved.protocol),
            resolved.username,
            resolved.host,
            resolved.port,
            remote_directory,
            auth,
            pin
        );
    }
    Ok(())
}

fn protocol_label(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Ftp => "ftp",
        Protocol::Ftps => "ftps",
        Protocol::Sftp => "sftp",
    }
}

fn add_preset(name: &str, preset: DestinationPreset) -> Result<()> {
    preset
        .validate()
        .with_context(|| format!("adding preset {name:?}"))?;
    let SavedPresets {
        database_path,
        mut database,
        saved,
    } = open_saved_presets()?;
    let existing = saved.find(name);
    let preset = DestinationPreset {
        id: existing.map_or_else(fresh_preset_id, |existing| existing.id.clone()),
        pinned_certificate: existing
            .filter(|existing| existing.host == preset.host)
            .and_then(|existing| existing.pinned_certificate.clone()),
        ..preset
    };
    if matches!(preset.auth, AuthMethod::Password) {
        let password = prompt_preset_password(name)?;
        keychain::store_password_for_host(&preset.id, &preset.resolve()?.host, &password)
            .context("storing the password in the OS keychain")?;
    }
    database.write::<StateError>(|writing| writing.save_destination(&preset, None))?;
    println!("saved preset {name} in {}", database_path.display());
    Ok(())
}

fn remove_preset(name: &str) -> Result<()> {
    let SavedPresets {
        database_path,
        mut database,
        saved,
    } = open_saved_presets()?;
    let Some(preset) = saved.find(name) else {
        bail!("no preset named {name:?} in {}", database_path.display());
    };
    database.write::<StateError>(|writing| writing.remove_destination(&preset.id))?;
    if let Err(failure) = keychain::delete_password(preset.keychain_account()) {
        println!("note: the keychain password was not deleted: {failure}");
    }
    if let Err(failure) = keychain::delete_passphrase(preset.keychain_account()) {
        println!("note: the key file passphrase was not deleted: {failure}");
    }
    println!("removed preset {name}");
    Ok(())
}

fn trust_preset(name: &str) -> Result<()> {
    let SavedPresets {
        mut database,
        saved,
        ..
    } = open_saved_presets()?;
    let preset = saved
        .find(name)
        .ok_or_else(|| anyhow!(TransferError::PresetNotFound { name: name.into() }))?;
    if preset.protocol != Protocol::Ftps {
        bail!("preset {name:?} is not an FTPS destination; only FTPS presets pin a certificate");
    }
    let destination = preset
        .resolve()
        .with_context(|| format!("resolving preset {name:?}"))?;
    let fingerprint = ftps_certificate_fingerprint(&destination, Duration::from_secs(30))
        .with_context(|| format!("fetching the certificate of {}", destination.host))?;
    println!("certificate SHA-256 fingerprint of {}:", destination.host);
    println!("{fingerprint}");
    if !confirm(&format!(
        "trust this certificate and pin it to preset {name}? [y/N] "
    ))? {
        println!("not pinned");
        return Ok(());
    }
    let mut is_pinned = false;
    database.write::<StateError>(|writing| {
        writing.change_destination(&preset.id, |saved| {
            if saved.host == preset.host {
                saved.pinned_certificate = Some(fingerprint);
                is_pinned = true;
            }
        })?;
        Ok(())
    })?;
    if !is_pinned {
        bail!("preset {name:?} was removed or changed meanwhile; the certificate is not pinned");
    }
    println!("pinned the certificate of preset {name}");
    Ok(())
}

fn confirm(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    std::io::stdout().flush().ok();
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .with_context(|| "cannot read the confirmation from the terminal")?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn prompt_preset_password(name: &str) -> Result<String> {
    rpassword::prompt_password(format!("Password for preset {name}: ")).with_context(
        || "cannot read a password from the terminal; enable a secret service or pass --key-file",
    )
}
