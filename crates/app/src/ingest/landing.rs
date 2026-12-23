use std::path::{Component, Path};

use super::IngestOrder;
use super::name_codes::hot_code_in_a_name;
use crate::state::State;

pub(crate) fn first_file_landing_line(state: &State) -> Option<String> {
    let order = IngestOrder::from_choices(
        &state.ingest.options,
        state.metadata_tools.active_template_file.as_deref(),
        &state.settings.code_replacement_files,
    )
    .ok()?;
    let first_file = state
        .ingest
        .available
        .all()
        .iter()
        .filter(|known| known.checked)
        .find_map(|known| known.first_file(&order.filters))?;
    let codes = state.metadata_tools.codes().set();
    let landing = first_file.destination_in(
        &order.layout,
        Some(&|name, file| hot_code_in_a_name(codes, name, file)),
        &order.destination,
    );
    Some(landing_line(&order.destination, &landing))
}

fn landing_line(destination: &Path, landing: &Path) -> String {
    let inside_destination = landing.strip_prefix(destination).unwrap_or(landing);
    let destination_name = destination.file_name().map(|name| name.to_string_lossy());
    let shown_parts = destination_name
        .into_iter()
        .chain(inside_destination.components().filter_map(normal_component));
    let shown: Vec<_> = shown_parts.collect();
    let leading = match destination
        .parent()
        .is_some_and(|parent| parent != Path::new(""))
    {
        true => "…/",
        false => "",
    };
    format!("→ {leading}{}", shown.join("/"))
}

fn normal_component(component: Component<'_>) -> Option<std::borrow::Cow<'_, str>> {
    match component {
        Component::Normal(part) => Some(part.to_string_lossy()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_destination_folder_then_what_lands_inside_it() {
        let destination = Path::new("/home/alex/Pictures/2026-12-01 Match day");
        let landing = destination.join("sub").join("_DSC8359.NEF");

        assert_eq!(
            landing_line(destination, &landing),
            "→ …/2026-12-01 Match day/sub/_DSC8359.NEF"
        );
    }

    #[test]
    fn a_file_straight_in_the_destination_shows_only_the_folder_and_the_name() {
        let destination = Path::new("/photos/match");

        assert_eq!(
            landing_line(destination, &destination.join("DSC_0001.NEF")),
            "→ …/match/DSC_0001.NEF"
        );
    }
}
