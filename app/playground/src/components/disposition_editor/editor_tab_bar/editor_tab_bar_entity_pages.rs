use dioxus::{
    events::EventsExtension,
    html::{span::span, GlobalAttributesExtension, GlobalAttributesTabindexExtension},
    prelude::{component, dioxus_signals, dioxus_vdom, html, rsx, Element, Key, NamedKey, Props},
    signals::{ReadableExt, Signal, WritableExt},
};

use crate::{
    components::disposition_editor::editor_tab_bar::{SUB_TAB_CLASS, TAB_ACTIVE, TAB_INACTIVE},
    editor_state::{EditorPage, EditorPageEntity},
};

#[component]
pub fn EditorTabBarEntityPages(active_page: Signal<EditorPage>) -> Element {
    let current_page = active_page.read().clone();

    rsx! {
        for sub in enum_iterator::all::<EditorPageEntity>() {
            {
                let sub_page = EditorPage::Entity(sub.clone());
                let is_active = current_page == sub_page;
                let css = format!(
                    "{SUB_TAB_CLASS} {}",
                    if is_active { TAB_ACTIVE } else { TAB_INACTIVE }
                );
                let tab_index = if is_active { "0" } else { "-1" };
                let sub_page_click = sub_page.clone();
                let sub_page_key = sub_page.clone();

                rsx! {
                    span {
                        key: "{sub.label()}",
                        role: "tab",
                        tabindex: "{tab_index}",
                        "aria-selected": if is_active { "true" } else { "false" },
                        class: "{css}",
                        onclick: {
                            let page = sub_page_click.clone();
                            move |_| {
                                active_page.set(page.clone());
                            }
                        },
                        onkeydown: {
                            let page = sub_page_key.clone();
                            move |evt| {
                                let activate = match evt.key() {
                                    Key::Named(NamedKey::Enter) => true,
                                    Key::Character(ref c) if c == " " => true,
                                    _ => false,
                                };
                                if activate {
                                    evt.prevent_default();
                                    active_page.set(page.clone());
                                }
                            }
                        },
                        "{sub.label()}"
                    }
                }
            }
        }
    }
}
