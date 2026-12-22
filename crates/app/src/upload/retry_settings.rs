use photorig_transfer::{Credential, DestinationPreset, ResolvedDestination};

pub(crate) struct JobSettings<'a> {
    pub(crate) preset_id: &'a mut Option<String>,
    pub(crate) destination_name: &'a mut String,
    pub(crate) destination: &'a mut ResolvedDestination,
    pub(crate) has_sent_bytes: bool,
}

// A job whose preset is gone keeps what it has.
pub(crate) fn take_the_presets_connection_settings(
    job: JobSettings,
    presets: &[DestinationPreset],
) -> Result<(), String> {
    let sent_with = preset_the_job_was_sent_with(
        job.preset_id.as_deref(),
        job.destination_name,
        &job.destination.credential,
        presets,
    );
    let Some(preset) = sent_with else {
        return Ok(());
    };
    let current = preset.resolve().map_err(|failure| failure.to_string())?;
    let is_on_another_server = !current.host.eq_ignore_ascii_case(&job.destination.host);
    if job.has_sent_bytes && is_on_another_server {
        return Err(format!(
            "{} now points at another server; send the photo again",
            preset.name
        ));
    }
    *job.preset_id = Some(preset.keychain_account().to_owned());
    job.destination_name.clone_from(&preset.name);
    *job.destination = ResolvedDestination {
        remote_directory: std::mem::take(&mut job.destination.remote_directory),
        ..current
    };
    Ok(())
}

pub(crate) fn preset_the_job_was_sent_with<'a>(
    preset_id: Option<&str>,
    destination_name: &str,
    credential: &Credential,
    presets: &'a [DestinationPreset],
) -> Option<&'a DestinationPreset> {
    let with_id = |id: &str| {
        presets
            .iter()
            .find(|preset| preset.keychain_account() == id)
    };
    // A queue saved before jobs kept the preset's id has it only as a password's account.
    let password_account = match credential {
        Credential::Keychain { account } => Some(account.as_str()),
        _ => None,
    };
    match preset_id.or(password_account) {
        Some(id) => with_id(id),
        None => presets
            .iter()
            .find(|preset| preset.name == destination_name),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use photorig_transfer::{AuthMethod, KeyPassphrase, Protocol};

    use super::*;

    fn preset() -> DestinationPreset {
        DestinationPreset {
            id: "agency-id".into(),
            name: "agency".into(),
            protocol: Protocol::Sftp,
            host: "sftp.agency.example".into(),
            port: Some(2222),
            user: "corrected".into(),
            remote_directory: "/elsewhere/{date}".into(),
            passive_mode: true,
            auth: AuthMethod::KeyFile {
                path: "/keys/corrected".into(),
            },
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }
    }

    fn job_destination(host: &str) -> ResolvedDestination {
        ResolvedDestination {
            protocol: Protocol::Ftp,
            host: host.into(),
            port: 21,
            username: "mistyped".into(),
            remote_directory: "/incoming/2026-12-01".into(),
            passive_mode: true,
            credential: Credential::Keychain {
                account: "agency-id".into(),
            },
            pinned_certificate: None,
        }
    }

    struct Job {
        preset_id: Option<String>,
        destination_name: String,
        destination: ResolvedDestination,
        has_sent_bytes: bool,
    }

    fn job_on(host: &str) -> Job {
        Job {
            preset_id: Some("agency-id".into()),
            destination_name: "old name".into(),
            destination: job_destination(host),
            has_sent_bytes: false,
        }
    }

    fn refresh(job: &mut Job, presets: &[DestinationPreset]) -> Result<(), String> {
        let settings = JobSettings {
            preset_id: &mut job.preset_id,
            destination_name: &mut job.destination_name,
            destination: &mut job.destination,
            has_sent_bytes: job.has_sent_bytes,
        };
        take_the_presets_connection_settings(settings, presets)
    }

    #[test]
    fn a_retry_takes_the_connection_from_the_preset_and_keeps_the_folder() {
        let mut job = job_on("sftp.agency.example");

        refresh(&mut job, &[preset()]).unwrap();

        assert_eq!(
            job.destination,
            ResolvedDestination {
                remote_directory: "/incoming/2026-12-01".into(),
                ..preset().resolve().unwrap()
            }
        );
        assert_eq!(job.destination_name, "agency");
    }

    #[test]
    fn a_job_that_sent_nothing_follows_its_preset_to_another_server() {
        let mut job = job_on("typo.agency.example");

        refresh(&mut job, &[preset()]).unwrap();

        assert_eq!(job.destination.host, "sftp.agency.example");
    }

    #[test]
    fn a_half_sent_job_is_not_redirected_to_another_server() {
        let mut job = Job {
            has_sent_bytes: true,
            ..job_on("old.agency.example")
        };

        let refusal = refresh(&mut job, &[preset()]);

        assert_eq!(
            refusal,
            Err("agency now points at another server; send the photo again".into())
        );
        assert_eq!(job.destination, job_destination("old.agency.example"));
    }

    #[test]
    fn a_job_whose_preset_is_gone_keeps_what_it_has_even_when_the_name_is_reused() {
        let mut job = job_on("old.agency.example");
        let namesake = DestinationPreset {
            id: "another-id".into(),
            name: "old name".into(),
            ..preset()
        };

        refresh(&mut job, &[namesake]).unwrap();

        assert_eq!(job.destination, job_destination("old.agency.example"));
    }

    #[test]
    fn a_job_saved_without_a_preset_id_is_matched_by_its_password_account_or_its_name() {
        let mut password_job = Job {
            preset_id: None,
            ..job_on("sftp.agency.example")
        };
        let mut key_job = Job {
            preset_id: None,
            destination_name: "agency".into(),
            ..job_on("sftp.agency.example")
        };
        key_job.destination.credential = Credential::KeyFile {
            path: PathBuf::from("/keys/mistyped"),
            passphrase: KeyPassphrase::NotGiven,
        };

        refresh(&mut password_job, &[preset()]).unwrap();
        refresh(&mut key_job, &[preset()]).unwrap();

        assert_eq!(password_job.destination.username, "corrected");
        assert_eq!(key_job.destination.username, "corrected");
    }
}
