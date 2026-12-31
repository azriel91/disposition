//! `<datalist>` elements for autocomplete on ID fields.
//!
//! Each datalist is populated from the current [`InputDiagram`] so that
//! `<input list="...">` fields get browser-native autocomplete suggestions.

use dioxus::{
    html::{datalist::datalist, option::option, GlobalAttributesExtension},
    prelude::{component, dioxus_signals, dioxus_vdom, html, rsx, Element, OptionExtension, Props},
    signals::{Memo, ReadableExt},
};
use disposition::{
    input_model::{theme::StyleAlias, InputDiagram},
    model_common::{entity::EntityType, Id, Set},
};

/// Well-known datalist element IDs that editor pages can reference via
/// `<input list="...">`.
pub mod list_ids {
    /// All `ThingId`s currently defined in `things`.
    pub const THING_IDS: &str = "thing_ids";
    /// All `EdgeGroupId`s from `thing_dependencies` and `thing_interactions`.
    pub const EDGE_GROUP_IDS: &str = "edge_group_ids";
    /// All `TagId`s from `tags`.
    pub const TAG_IDS: &str = "tag_ids";
    /// All `ProcessId`s from `processes`.
    pub const PROCESS_IDS: &str = "process_ids";
    /// All `ProcessStepId`s from every process's `steps`.
    pub const PROCESS_STEP_IDS: &str = "process_step_ids";

    /// Returns the datalist element ID scoped to a single process's steps.
    ///
    /// Use this for `<input list="...">` fields that should only suggest steps
    /// belonging to the given process, e.g. step dependency inputs.
    ///
    /// Valid values: `process_step_ids_for("proc_app_dev")` ->
    /// `"process_step_ids_proc_app_dev"`.
    pub fn process_step_ids_for(process_id: &str) -> String {
        format!("process_step_ids_{process_id}")
    }
    /// Union of thing, edge-group, tag, process, and process-step IDs.
    pub const ENTITY_IDS: &str = "entity_ids";
    /// Union of base theme and user-defined `EntityTypeId` values.
    pub const ENTITY_TYPE_IDS: &str = "entity_type_ids";
    /// User-defined (non-built-in) entity type values currently in use
    /// across `entity_types`. Users can also type new custom values.
    pub const ENTITY_TYPE_IDS_CUSTOM: &str = "entity_type_ids_custom";
    /// Built-in + user-defined `StyleAlias` values.
    pub const STYLE_ALIASES: &str = "style_aliases";
}

/// Renders all `<datalist>` elements derived from the current
/// [`InputDiagram`].
///
/// Place this component once near the root of the editor so that every
/// `<input list="...">` in any editor page can reference the datalists by
/// their well-known IDs.
#[component]
pub fn EditorDataLists(input_diagram: Memo<InputDiagram<'static>>) -> Element {
    let diagram = input_diagram.read();

    // === Collect IDs === //

    let thing_ids: Vec<String> = diagram
        .things
        .thing_ids_recursive()
        .into_iter()
        .map(|id| id.as_str().to_owned())
        .collect();

    let edge_group_ids: Vec<String> = diagram
        .thing_dependencies
        .keys()
        .chain(diagram.thing_interactions.keys())
        .map(|id| id.as_str().to_owned())
        .collect();

    let tag_ids: Vec<String> = diagram
        .tags
        .keys()
        .map(|id| id.as_str().to_owned())
        .collect();

    let process_ids: Vec<String> = diagram
        .processes
        .keys()
        .map(|id| id.as_str().to_owned())
        .collect();

    let process_step_ids: Vec<String> = diagram
        .processes
        .values()
        .flat_map(|proc| proc.steps.keys())
        .map(|id| id.as_str().to_owned())
        .collect();

    // Per-process step IDs, so that step dependency inputs can suggest only the
    // steps belonging to the same process.
    let process_step_ids_by_process: Vec<(String, Vec<String>)> = diagram
        .processes
        .iter()
        .map(|(process_id, process_diagram)| {
            let step_ids: Vec<String> = process_diagram
                .steps
                .keys()
                .map(|id| id.as_str().to_owned())
                .collect();
            (process_id.as_str().to_owned(), step_ids)
        })
        .collect();

    // Entity IDs = union of all the above.
    let entity_ids: Vec<String> = thing_ids
        .iter()
        .chain(edge_group_ids.iter())
        .chain(tag_ids.iter())
        .chain(process_ids.iter())
        .chain(process_step_ids.iter())
        .cloned()
        .collect();

    // Custom entity type IDs = non-built-in EntityType values currently
    // assigned in entity_types, plus keys from theme_types_styles that
    // are not built-in.
    let entity_type_ids_custom = {
        let mut custom_types = Set::<String>::new();
        diagram.entity_types.values().for_each(|types_set| {
            for entity_type in types_set.iter() {
                if !entity_type.clone().is_built_in() {
                    let id_str = entity_type.as_str().to_owned();
                    if !custom_types.contains(&id_str) {
                        custom_types.insert(id_str);
                    }
                }
            }
        });
        // Also include custom keys from theme_types_styles so the user
        // sees types that already have styles defined.
        diagram
            .theme_types_styles
            .keys()
            .for_each(|entity_type_id| {
                let id_str = entity_type_id.as_str().to_owned();
                if !custom_types.contains(&id_str)
                    && let Ok(id) = Id::new(&id_str)
                {
                    let et = EntityType::from(id.into_static());
                    if !et.is_built_in() {
                        custom_types.insert(id_str);
                    }
                }
            });

        custom_types.sort();

        custom_types
    };

    // Entity type IDs = base theme types + user-defined types.
    let entity_type_ids = {
        let input_diagram_base = InputDiagram::base();
        let base_entity_type_ids = input_diagram_base.theme_types_styles.keys();
        let input_diagram_entity_type_ids = diagram.theme_types_styles.keys();

        base_entity_type_ids
            .chain(input_diagram_entity_type_ids)
            .fold(
                Set::<String>::new(),
                |mut entity_type_ids, entity_type_id| {
                    let id_str = entity_type_id.as_str().to_owned();
                    if !(entity_type_ids.contains(&id_str)) {
                        entity_type_ids.insert(id_str);
                    }
                    entity_type_ids
                },
            )
    };

    // Style aliases = builtins + user-defined custom aliases.
    let style_alias_values = {
        let input_diagram_base = InputDiagram::base();
        let base_style_aliases = input_diagram_base.theme_default.style_aliases.keys();
        let input_diagram_style_aliases = diagram.theme_default.style_aliases.keys();

        base_style_aliases.chain(input_diagram_style_aliases).fold(
            Set::<StyleAlias>::new(),
            |mut style_alias_values, style_alias| {
                if !(style_alias_values.contains(style_alias)) {
                    style_alias_values.insert(style_alias.clone());
                }
                style_alias_values
            },
        )
    };

    rsx! {
        // === thing_ids === //
        datalist {
            id: list_ids::THING_IDS,
            for id in thing_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === edge_group_ids === //
        datalist {
            id: list_ids::EDGE_GROUP_IDS,
            for id in edge_group_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === tag_ids === //
        datalist {
            id: list_ids::TAG_IDS,
            for id in tag_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === process_ids === //
        datalist {
            id: list_ids::PROCESS_IDS,
            for id in process_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === process_step_ids === //
        datalist {
            id: list_ids::PROCESS_STEP_IDS,
            for id in process_step_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === process_step_ids scoped per process === //
        for (process_id , step_ids) in process_step_ids_by_process.iter() {
            datalist {
                key: "{process_id}",
                id: list_ids::process_step_ids_for(process_id),
                for id in step_ids.iter() {
                    option { value: "{id}" }
                }
            }
        }

        // === entity_ids (union) === //
        datalist {
            id: list_ids::ENTITY_IDS,
            for id in entity_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === entity_type_ids === //
        datalist {
            id: list_ids::ENTITY_TYPE_IDS,
            for id in entity_type_ids.iter() {
                option { value: "{id}" }
            }
        }

        // === entity_type_ids_custom === //
        datalist {
            id: list_ids::ENTITY_TYPE_IDS_CUSTOM,
            for id in entity_type_ids_custom.iter() {
                option { value: "{id}" }
            }
        }

        // === style_aliases === //
        datalist {
            id: list_ids::STYLE_ALIASES,
            for alias in style_alias_values.iter() {
                option { value: "{alias}" }
            }
        }
    }
}
