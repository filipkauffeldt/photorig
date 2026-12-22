use std::path::Path;

use photorig_ingest::NamedFile;
use photorig_meta::{CodeReplacementSet, ExpansionContext, expand_hot_codes_then_variables};

pub(crate) fn hot_code_in_a_name(
    codes: &CodeReplacementSet,
    name: &str,
    file: &NamedFile,
) -> Option<String> {
    codes.declares_hot_code(name).then(|| {
        let context = expansion_context_while_naming(file);
        expand_hot_codes_then_variables(&format!("[{name}]"), &context, codes)
    })
}

fn expansion_context_while_naming(file: &NamedFile) -> ExpansionContext {
    ExpansionContext {
        file_path: Some(file.path_on_card.display().to_string()),
        photo_folder: (file.path_on_card.parent())
            .and_then(Path::file_name)
            .map(|folder| folder.to_string_lossy().into_owned()),
        capture_time: Some(file.captured.format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
        now: Some(file.captured),
        camera_model: file.camera.and_then(|camera| camera.model.clone()),
        camera_serial: file.camera.and_then(|camera| camera.serial.clone()),
        shooting: file.shooting.cloned().unwrap_or_default(),
        sequence: Some(u64::from(file.sequence_number)),
        ..ExpansionContext::default()
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDateTime;
    use photorig_meta::parse_code_replacement_file;

    use super::*;

    #[test]
    fn a_code_inside_a_hot_codes_value_stays_as_written_in_a_name() {
        let table = parse_code_replacement_file("//##\tdesk\n//??\t=d=\nd\tSport");
        let codes = CodeReplacementSet::merged(&[table], None, None);
        let file = NamedFile {
            path_on_card: Path::new("DCIM/100NIKON/DSC_0001.NEF"),
            captured: NaiveDateTime::default(),
            camera: None,
            shooting: None,
            sequence_number: 1,
        };

        let value = hot_code_in_a_name(&codes, "desk", &file);

        assert_eq!(value.as_deref(), Some("=d="));
    }
}
