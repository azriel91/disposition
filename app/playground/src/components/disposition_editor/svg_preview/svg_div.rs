use dioxus::{
    html::{div::div, GlobalAttributesExtension},
    prelude::{component, dioxus_signals, dioxus_vdom, html, rsx, Element, Props},
    signals::Memo,
};

/// Uses `dangerous_inner_html` to render an SVG string into a div.
#[component]
pub fn SvgDiv(class: &'static str, svg: Memo<String>) -> Element {
    rsx! {
        div {
            class,
            dangerous_inner_html: svg(),
        }
    }
}
