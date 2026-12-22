use std::path::Path;

use photorig_ingest::NamedFile;
use photorig_meta::{CodeReplacementSet, ExpansionContext, expand_codes_then_variables};

pub(crate) fn hot_code_in_a_name(
    codes: &CodeReplacementSet,
    name: &str,
    file: &NamedFile,
) -> Option<String> {
    codes.declares_hot_code(name).then(|| {
        let context = expansion_context_while_naming(file);
        expand_codes_then_variables(&format!("[{name}]"), &context, Some(codes)).text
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
