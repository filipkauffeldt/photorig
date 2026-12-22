use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use photorig_core::{ColorLabel, MetadataFields, Rating};
use photorig_meta::{
    CodeReplacementSet, ExpansionContext, FieldMode, FieldName, FieldValue, MetadataTemplate,
    PhotoMetadata, expand_codes_then_variables, fields, read_photo_metadata, write_photo_metadata,
};

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    #[command(about = "Print a photo's metadata as TOML")]
    Read {
        #[arg(required = true, help = "A photo, or an .xmp file")]
        file: PathBuf,
    },
    #[command(about = "Set or clear metadata fields on a photo")]
    Write {
        #[arg(required = true, help = "A photo, or an .xmp file")]
        file: PathBuf,
        #[arg(
            long = "set",
            value_name = "KEY=VALUE",
            help = "Field to set; keywords take comma-separated values"
        )]
        sets: Vec<String>,
        #[arg(long = "clear", value_name = "KEY", help = "Field to clear")]
        clears: Vec<String>,
    },
    #[command(about = "Apply a .toml or Photo Mechanic .XMP template to photos")]
    ApplyTemplate {
        #[arg(required = true, help = "Template file")]
        template: PathBuf,
        #[arg(required = true, help = "Photos to apply it to")]
        files: Vec<PathBuf>,
        #[arg(
            long,
            value_enum,
            help = "Mode for a Photo Mechanic .XMP import (default: replace)"
        )]
        mode: Option<TemplateMode>,
        #[arg(long = "codes", value_name = "FILE", help = "Code replacement file")]
        codes: Vec<PathBuf>,
    },
    #[command(about = "Expand codes and variables in text")]
    Expand {
        #[arg(required = true, help = "Text with =codes= and {variables}")]
        text: String,
        #[arg(long = "codes", value_name = "FILE", help = "Code replacement file")]
        codes: Vec<PathBuf>,
    },
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum TemplateMode {
    Replace,
    FillEmpty,
    Append,
}

impl TemplateMode {
    fn field_mode(self) -> FieldMode {
        match self {
            TemplateMode::Replace => FieldMode::Replace,
            TemplateMode::FillEmpty => FieldMode::FillEmpty,
            TemplateMode::Append => FieldMode::Append,
        }
    }
}

pub fn run(arguments: Args) -> Result<()> {
    match arguments.command {
        Command::Read { file } => read(&file),
        Command::Write { file, sets, clears } => write(&file, &sets, &clears),
        Command::ApplyTemplate {
            template,
            files,
            mode,
            codes,
        } => apply_template(&template, &files, mode, &codes),
        Command::Expand { text, codes } => expand(&text, &codes),
    }
}

fn read(file: &Path) -> Result<()> {
    let metadata = read_photo_metadata(file)
        .with_context(|| format!("reading metadata of {}", file.display()))?;
    print_metadata(&metadata);
    Ok(())
}

fn write(file: &Path, sets: &[String], clears: &[String]) -> Result<()> {
    let mut metadata = read_photo_metadata(file)
        .with_context(|| format!("reading metadata of {}", file.display()))?;
    let mut changes = Vec::new();
    for key in clears {
        let field = field_of(key)?;
        fields::set(&mut metadata.fields, field, None);
        changes.push(field);
    }
    for assignment in sets {
        let (key, value) = assignment
            .split_once('=')
            .with_context(|| format!("{assignment:?} is not KEY=VALUE"))?;
        let field = field_of(key)?;
        fields::set(
            &mut metadata.fields,
            field,
            Some(parse_value(field, value)?),
        );
        changes.push(field);
    }
    write_photo_metadata(file, &metadata)
        .with_context(|| format!("writing metadata of {}", file.display()))?;
    for field in changes {
        println!(
            "{} = {}",
            field.as_key(),
            field_display(&metadata.fields, field)
        );
    }
    Ok(())
}

fn apply_template(
    template_path: &Path,
    files: &[PathBuf],
    mode: Option<TemplateMode>,
    codes: &[PathBuf],
) -> Result<()> {
    let template = load_template_importing_in(template_path, mode)
        .with_context(|| format!("loading template {}", template_path.display()))?;
    let code_set = load_codes(codes)?;
    for file in files {
        let current = read_photo_metadata(file)
            .with_context(|| format!("reading metadata of {}", file.display()))?;
        let context = ExpansionContext {
            file_path: Some(file.display().to_string()),
            file_name: file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            fields: Some(current.fields.clone()),
            ..ExpansionContext::default()
        };
        let application =
            photorig_meta::apply_template(&template, &current.fields, &context, code_set.as_ref());
        let mut updated = current.clone();
        updated.fields = application.fields.clone();
        if let Some(rating) = application.rating.and_then(Rating::new) {
            updated.set_rating(rating);
        }
        if let Some(label) = application.label {
            updated.set_label(label.color());
        }
        if let Some(tagged) = application.tagged {
            updated.tagged = tagged;
        }
        if application.preserved_xmp.is_some() {
            updated.unshown_contact_info = application.preserved_xmp;
        }
        write_photo_metadata(file, &updated)
            .with_context(|| format!("writing metadata of {}", file.display()))?;
        print!("{}", file.display());
        if application.unresolved.is_empty() {
            println!();
        } else {
            println!(" unresolved: {}", application.unresolved.join(" "));
        }
    }
    Ok(())
}

fn load_template_importing_in(
    path: &Path,
    mode: Option<TemplateMode>,
) -> photorig_meta::Result<MetadataTemplate> {
    match mode.filter(|_| photorig_meta::is_xmp_path(path)) {
        Some(mode) => photorig_meta::import_photomechanic_template(path, mode.field_mode()),
        None => photorig_meta::load_template(path),
    }
}

fn expand(text: &str, codes: &[PathBuf]) -> Result<()> {
    let code_set = load_codes(codes)?;
    let context = ExpansionContext::default();
    let outcome = expand_codes_then_variables(text, &context, code_set.as_ref());
    println!("{}", outcome.text);
    if !outcome.unresolved.is_empty() {
        eprintln!("unresolved: {}", outcome.unresolved.join(" "));
    }
    Ok(())
}

fn load_codes(paths: &[PathBuf]) -> Result<Option<CodeReplacementSet>> {
    if paths.is_empty() {
        return Ok(None);
    }
    let mut tables = Vec::new();
    for path in paths {
        tables.push(
            photorig_meta::load_code_replacement_file(path)
                .with_context(|| format!("loading codes {}", path.display()))?,
        );
    }
    Ok(Some(CodeReplacementSet::merged(&tables, None, None)))
}

fn field_of(key: &str) -> Result<FieldName> {
    FieldName::from_key(key)
        .with_context(|| format!("unknown field {key:?} (see the keys in `cull meta read` output)"))
}

fn parse_value(field: FieldName, value: &str) -> Result<FieldValue> {
    if field == FieldName::Urgency {
        let urgency = (value.parse().ok())
            .filter(|urgency| (1..=8).contains(urgency))
            .with_context(|| format!("{value:?} is not an urgency from 1 to 8"))?;
        return Ok(FieldValue::Number(urgency));
    }
    if field.takes_a_list() {
        return Ok(FieldValue::List(
            value.split(',').map(str::trim).map(str::to_owned).collect(),
        ));
    }
    Ok(FieldValue::Text(value.to_owned()))
}

fn print_metadata(metadata: &PhotoMetadata) {
    for field in FieldName::ALL {
        println!(
            "{} = {}",
            field.as_key(),
            field_display(&metadata.fields, field)
        );
    }
    match metadata.raw_rating {
        Some(raw_rating) => println!("rating = {raw_rating}"),
        None => println!("rating = {}", i8::from(metadata.rating)),
    }
    let label = metadata.raw_label.clone().or_else(|| {
        metadata
            .label
            .map(|label| color_label_name(label).to_owned())
    });
    println!("label = {}", toml::Value::String(label.unwrap_or_default()));
    println!("tagged = {}", metadata.tagged);
}

fn field_display(fields: &MetadataFields, field: FieldName) -> String {
    match fields::value(fields, field) {
        Some(FieldValue::Text(text)) => toml::Value::String(text).to_string(),
        Some(FieldValue::Number(number)) => number.to_string(),
        Some(FieldValue::List(items)) => {
            toml::Value::Array(items.iter().cloned().map(toml::Value::String).collect()).to_string()
        }
        None if field.takes_a_list() => "[]".to_owned(),
        None => "\"\"".to_owned(),
    }
}

fn color_label_name(label: ColorLabel) -> &'static str {
    match label {
        ColorLabel::Red => "red",
        ColorLabel::Yellow => "yellow",
        ColorLabel::Green => "green",
        ColorLabel::Blue => "blue",
        ColorLabel::Purple => "purple",
    }
}
