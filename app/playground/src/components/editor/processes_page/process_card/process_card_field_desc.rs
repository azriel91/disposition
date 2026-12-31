//! Process description field.
//!
//! Extracted from [`ProcessCard`] to keep the parent component concise.
//!
//! [`ProcessCard`]: super::ProcessCard

use dioxus::{
    events::EventsExtension,
    html::{
        div::div, label::label, textarea::textarea, GlobalAttributesExtension,
        GlobalAttributesTabindexExtension,
    },
    prelude::{
        component, dioxus_signals, dioxus_vdom, html, rsx, Element, Props, TextareaExtension,
    },
    signals::{Signal, WritableExt},
};
use disposition::input_model::InputDiagram;
use disposition_input_rt::ProcessesPageOps;

use crate::components::editor::{
    common::{FieldNav, ROW_CLASS_SIMPLE, TEXTAREA_CLASS},
    processes_page::DATA_ATTR,
};

/// Process description textarea.
///
/// Displays a labelled textarea for the process's markdown description.
/// Updates are applied immediately via
/// [`ProcessesPageOps::process_desc_update`].
#[component]
pub(crate) fn ProcessCardFieldDesc(
    input_diagram: Signal<InputDiagram<'static>>,
    process_id: String,
    entry_desc: String,
) -> Element {
    rsx! {
        div {
            class: ROW_CLASS_SIMPLE,

            label {
                class: "text-xs text-gray-500 w-20",
                "Description"
            }
            textarea {
                class: TEXTAREA_CLASS,
                tabindex: "-1",
                placeholder: "Process description (markdown)",
                value: "{entry_desc}",
                onchange: {
                    let process_id = process_id.clone();
                    move |evt: dioxus::events::FormEvent| {
                        ProcessesPageOps::process_desc_update(&mut input_diagram.write(), &process_id, &evt.value());
                    }
                },
                onkeydown: FieldNav::value_onkeydown(DATA_ATTR),
            }
        }
    }
}
