use blitz_traits::{
    events::{
        BlitzInputEvent, BlitzMouseButtonEvent, DomEvent, DomEventData, MouseEventButton,
        MouseEventButtons,
    },
    navigation::NavigationOptions,
};
use markup5ever::local_name;

use crate::{BaseDocument, node::SpecialElementData};

pub(crate) fn handle_mousemove(
    doc: &mut BaseDocument,
    x: f32,
    y: f32,
    buttons: MouseEventButtons,
) -> bool {
    let changed = doc.set_hover_to(x, y);

    if !buttons.contains(MouseEventButtons::Primary) {
        doc.editor_scroll_drag = None;
        doc.editor_selection_drag = None;
    } else if let Some((node_id, previous_y)) = doc.editor_scroll_drag
        && let Some(node) = doc.nodes.get_mut(node_id)
        && let Some((_, _, height)) = node.growing_editor_scrollbar()
    {
        let max_scroll = f64::from(node.final_layout.scroll_height());
        let travel = scrollbar_travel(node, height);
        if travel > 0.0 {
            let delta = (f64::from(y) - previous_y) * max_scroll / travel;
            node.scroll_offset.y = (node.scroll_offset.y + delta).clamp(0.0, max_scroll);
        }
        doc.editor_scroll_drag = Some((node_id, f64::from(y)));
        return true;
    }

    let Some(node) = doc
        .editor_selection_drag
        .and_then(|id| doc.nodes.get_mut(id))
    else {
        return changed;
    };
    let content_origin = node.absolute_position(
        node.final_layout.padding.left + node.final_layout.border.left,
        node.final_layout.padding.top + node.final_layout.border.top,
    );
    let Some(element) = node.data.downcast_element_mut() else {
        return changed;
    };
    if element.attr(local_name!("disabled")).is_some() {
        return changed;
    }
    if let SpecialElementData::TextInput(input) = &mut element.special_data {
        let scale = doc.viewport.scale_f64() as f32;
        input
            .editor
            .driver(&mut doc.font_ctx.lock().unwrap(), &mut doc.layout_ctx)
            .extend_selection_to_point(
                (x - content_origin.x) * scale,
                (y - content_origin.y) * scale,
            );
        return true;
    }
    changed
}

fn scrollbar_travel(node: &crate::node::Node, thumb_height: f64) -> f64 {
    f64::from(node.final_layout.size.height) - 4.0 - thumb_height
}

pub(crate) fn handle_mousedown(
    doc: &mut BaseDocument,
    target: usize,
    x: f32,
    y: f32,
    button: MouseEventButton,
    extend: bool,
) {
    if button != MouseEventButton::Main {
        return;
    }
    doc.editor_scroll_drag = None;
    doc.editor_selection_drag = None;
    let Some(hit) = doc.hit(x, y) else {
        return;
    };
    if hit.node_id != target {
        return;
    }

    let node = &mut doc.nodes[target];
    if let Some((left, top, height)) = node.growing_editor_scrollbar()
        && f64::from(hit.x) >= left - 2.0
    {
        let track_travel = scrollbar_travel(node, height);
        if track_travel > 0.0 {
            let local_y = f64::from(hit.y) - node.scroll_offset.y;
            if !(top..=top + height).contains(&local_y) {
                let fraction = ((local_y - 2.0 - height / 2.0) / track_travel).clamp(0.0, 1.0);
                node.scroll_offset.y = fraction * f64::from(node.final_layout.scroll_height());
            }
            doc.editor_scroll_drag = Some((target, f64::from(y)));
            doc.shell_provider.request_redraw();
        }
        return;
    }
    let Some(el) = node.data.downcast_element_mut() else {
        return;
    };

    let disabled = el.attr(local_name!("disabled")).is_some();
    if disabled {
        return;
    }

    if let SpecialElementData::TextInput(ref mut text_input_data) = el.special_data {
        let content_box_offset = taffy::Point {
            x: node.final_layout.padding.left + node.final_layout.border.left,
            y: node.final_layout.padding.top + node.final_layout.border.top,
        };
        let x = (hit.x - content_box_offset.x) as f64 * doc.viewport.scale_f64();
        let y = (hit.y - content_box_offset.y) as f64 * doc.viewport.scale_f64();

        {
            let mut fonts = doc.font_ctx.lock().unwrap();
            let mut driver = text_input_data
                .editor
                .driver(&mut fonts, &mut doc.layout_ctx);
            if extend && doc.focus_node_id == Some(target) {
                driver.extend_selection_to_point(x as f32, y as f32);
            } else {
                driver.move_to_point(x as f32, y as f32);
            }
        }
        doc.editor_selection_drag = Some(target);
        doc.set_focus_to(hit.node_id);
    }
}

pub(crate) fn handle_mouseup<F: FnMut(DomEvent)>(
    doc: &mut BaseDocument,
    target: usize,
    event: &BlitzMouseButtonEvent,
    mut dispatch_event: F,
) {
    if doc.devtools().highlight_hover {
        let mut node = doc.get_node(target).unwrap();
        if event.button == MouseEventButton::Secondary {
            if let Some(parent_id) = node.layout_parent.get() {
                node = doc.get_node(parent_id).unwrap();
            }
        }
        doc.debug_log_node(node.id);
        doc.devtools_mut().highlight_hover = false;
        return;
    }

    // Determine whether to dispatch a click event
    let do_click = true;
    // let do_click = doc.mouse_down_node.is_some_and(|mouse_down_id| {
    //     // Anonymous node ids are unstable due to tree reconstruction. So we compare the id
    //     // of the first non-anonymous ancestor.
    //     mouse_down_id == target
    //         || doc.non_anon_ancestor_if_anon(mouse_down_id) == doc.non_anon_ancestor_if_anon(target)
    // });

    // Dispatch a click event
    if do_click && event.button == MouseEventButton::Main {
        dispatch_event(DomEvent::new(target, DomEventData::Click(event.clone())));
    }
}

pub(crate) fn handle_click<F: FnMut(DomEvent)>(
    doc: &mut BaseDocument,
    target: usize,
    event: &BlitzMouseButtonEvent,
    mut dispatch_event: F,
) {
    let mut maybe_node_id = Some(target);
    while let Some(node_id) = maybe_node_id {
        let maybe_element = {
            let node = &mut doc.nodes[node_id];
            node.data.downcast_element_mut()
        };

        let Some(el) = maybe_element else {
            maybe_node_id = doc.nodes[node_id].parent;
            continue;
        };

        let disabled = el.attr(local_name!("disabled")).is_some();
        if disabled {
            return;
        }

        if let SpecialElementData::TextInput(_) = el.special_data {
            return;
        }

        match el.name.local {
            local_name!("input") if el.attr(local_name!("type")) == Some("checkbox") => {
                let is_checked = BaseDocument::toggle_checkbox(el);
                let value = is_checked.to_string();
                dispatch_event(DomEvent::new(
                    node_id,
                    DomEventData::Input(BlitzInputEvent { value }),
                ));
                doc.set_focus_to(node_id);
                return;
            }
            local_name!("input") if el.attr(local_name!("type")) == Some("radio") => {
                let radio_set = el.attr(local_name!("name")).unwrap().to_string();
                BaseDocument::toggle_radio(doc, radio_set, node_id);

                // TODO: make input event conditional on value actually changing
                let value = String::from("true");
                dispatch_event(DomEvent::new(
                    node_id,
                    DomEventData::Input(BlitzInputEvent { value }),
                ));

                BaseDocument::set_focus_to(doc, node_id);

                return;
            }
            // Clicking labels triggers click, and possibly input event, of associated input
            local_name!("label") => {
                if let Some(target_node_id) = doc.label_bound_input_element(node_id).map(|n| n.id) {
                    // Apply default click event action for target node
                    let target_node = doc.get_node_mut(target_node_id).unwrap();
                    let syn_event = target_node.synthetic_click_event_data(event.mods);
                    handle_click(doc, target_node_id, &syn_event, dispatch_event);
                    return;
                }
            }
            local_name!("a") => {
                if let Some(href) = el.attr(local_name!("href")) {
                    if let Some(url) = doc.url.resolve_relative(href) {
                        doc.navigation_provider.navigate_to(NavigationOptions::new(
                            url,
                            String::from("text/plain"),
                            doc.id(),
                        ));
                    } else {
                        println!("{href} is not parseable as a url. : {:?}", *doc.url)
                    }
                    return;
                } else {
                    println!("Clicked link without href: {:?}", el.attrs());
                }
            }
            local_name!("input")
                if el.is_submit_button() || el.attr(local_name!("type")) == Some("submit") =>
            {
                if let Some(form_owner) = doc.controls_to_form.get(&node_id) {
                    doc.submit_form(*form_owner, node_id);
                }
            }
            #[cfg(feature = "file_input")]
            local_name!("input") if el.attr(local_name!("type")) == Some("file") => {
                use crate::qual_name;
                //TODO: Handle accept attribute https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Attributes/accept by passing an appropriate filter
                let multiple = el.attr(local_name!("multiple")).is_some();
                let files = doc.shell_provider.open_file_dialog(multiple, None);

                if let Some(file) = files.first() {
                    el.attrs
                        .set(qual_name!("value", html), &file.to_string_lossy());
                }
                let text_content = match files.len() {
                    0 => "No Files Selected".to_string(),
                    1 => files
                        .first()
                        .unwrap()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    x => format!("{x} Files Selected"),
                };

                if files.is_empty() {
                    el.special_data = SpecialElementData::None;
                } else {
                    el.special_data = SpecialElementData::FileInput(files.into())
                }
                let child_label_id = doc.nodes[node_id].children[1];
                let child_text_id = doc.nodes[child_label_id].children[0];
                let text_data = doc.nodes[child_text_id]
                    .text_data_mut()
                    .expect("Text data not found");
                text_data.content = text_content;
            }
            _ => {}
        }

        // No match. Recurse up to parent.
        maybe_node_id = doc.nodes[node_id].parent;
    }

    // If nothing is matched then clear focus
    doc.clear_focus();
}
