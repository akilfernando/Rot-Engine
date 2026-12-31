use crate::strings::Text;
use eframe::egui;
use rot_render::frame_debugger::{Capture, Event, Failure, Kind, Pass, Request};
use std::time::{Duration, Instant};

#[derive(PartialEq)]
pub(super) struct Scope {
    pub revision: u64,
    pub assets: Option<u64>,
    pub play: Option<(crate::behavior_worker::RunKey, Option<u64>, String)>,
}

#[derive(Default)]
pub(super) struct FrameDebugger {
    scope: Option<Scope>,
    request: Option<(Request, Instant)>,
    capture: Option<Capture>,
    selected: usize,
    scroll_selection: bool,
    event_focus: Option<egui::Id>,
    image: Option<(usize, egui::TextureHandle)>,
    failure: Option<Failure>,
}

impl FrameDebugger {
    pub fn release(&mut self) {
        self.scope = None;
        if let Some((request, _)) = self.request.take() {
            request.cancel();
        }
        self.capture = None;
        self.image = None;
        self.failure = None;
        self.selected = 0;
        self.scroll_selection = false;
        self.event_focus = None;
    }

    pub fn active(&self) -> bool {
        self.request.is_some() || self.capture.is_some()
    }

    pub fn observe(&mut self, scope: Scope) {
        if self.scope.as_ref() != Some(&scope) {
            if self.scope.is_some() {
                self.release();
            }
            self.scope = Some(scope);
        }
    }

    pub fn request(&self) -> Option<Request> {
        self.request
            .as_ref()
            .filter(|(request, _)| request.armed())
            .map(|(request, _)| request.clone())
    }

    #[cfg(test)]
    pub(super) fn arm_for_test(&mut self) {
        self.release();
        self.request = Some((Request::default(), Instant::now()));
    }

    pub fn unavailable(&mut self) {
        if let Some((request, _)) = self.request.take() {
            request.cancel();
            self.failure = Some(Failure::NoImage);
        }
    }

    fn install(&mut self, capture: Capture) {
        self.selected = capture.events.len().saturating_sub(1);
        self.scroll_selection = true;
        self.capture = Some(capture);
    }

    fn sync(&mut self, ctx: &egui::Context) {
        let Some((request, start)) = &self.request else {
            return;
        };
        if let Some(result) = request.take() {
            self.request = None;
            match result {
                Ok(capture) => self.install(capture),
                Err(failure) => self.failure = Some(failure),
            }
        } else if start.elapsed() >= Duration::from_secs(5) {
            request.cancel();
            self.request = None;
            self.failure = Some(Failure::NoImage);
        } else {
            // While armed only, keep the native event loop polling the GPU
            // until the resulting map and submission callbacks arrive.
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    /// Takes navigation before Scene shortcuts such as Home (Free View).
    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        let Some((id, capture)) = self.event_focus.zip(self.capture.as_ref()) else {
            return;
        };
        if !ctx.memory(|memory| memory.focused() == Some(id)) {
            return;
        }
        let key = ctx.input_mut(|input| {
            [
                egui::Key::ArrowLeft,
                egui::Key::ArrowRight,
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::Home,
                egui::Key::End,
            ]
            .into_iter()
            .find(|key| input.consume_key(egui::Modifiers::NONE, *key))
        });
        if let Some(key) = key {
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            let end = capture.events.len().saturating_sub(1);
            self.selected = match key {
                egui::Key::ArrowUp | egui::Key::ArrowLeft => self.selected.saturating_sub(1),
                egui::Key::ArrowDown | egui::Key::ArrowRight => (self.selected + 1).min(end),
                egui::Key::Home => 0,
                _ => end,
            };
            self.scroll_selection = true;
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mesh_name: impl Fn(&str) -> Option<String>,
        material_name: impl Fn(&str) -> Option<String>,
    ) {
        self.sync(ui.ctx());
        ui.horizontal(|ui| {
            let capture = if self.capture.is_some() {
                Text::FrameDebugRecapture
            } else {
                Text::FrameDebugCapture
            };
            if ui
                .add_enabled(self.request.is_none(), egui::Button::new(capture.plain()))
                .on_hover_text(Text::FrameDebugCaptureTip.plain())
                .clicked()
            {
                self.release();
                self.request = Some((Request::default(), Instant::now()));
                ui.ctx().request_repaint();
            }
            if ui
                .add_enabled(
                    self.request.is_some() || self.capture.is_some(),
                    egui::Button::new(Text::FrameDebugRelease.plain()),
                )
                .on_hover_text(Text::FrameDebugReleaseTip.plain())
                .clicked()
            {
                self.release();
            }
            if let Some(capture) = &self.capture {
                ui.weak(format!(
                    "{} {} · {} × {} · {}× MSAA",
                    Text::FrameDebugFrame.plain(),
                    capture.frame,
                    capture.viewport_size[0],
                    capture.viewport_size[1],
                    capture.samples
                ))
                .on_hover_text(format!(
                    "{} {} × {}",
                    Text::FrameDebugRenderSize.plain(),
                    capture.render_size[0],
                    capture.render_size[1]
                ));
            }
        });
        let Some(capture) = &self.capture else {
            let text = match self.failure {
                Some(Failure::NoImage) => Text::FrameDebugUnavailable,
                Some(Failure::TooLarge) => Text::FrameDebugTooLarge,
                Some(Failure::UnsupportedFormat) => Text::FrameDebugFormat,
                Some(Failure::Readback) => Text::FrameDebugReadback,
                None if self.request.is_some() => Text::FrameDebugWaiting,
                None => Text::FrameDebugEmpty,
            };
            ui.weak(text.plain());
            return;
        };
        if capture.events.is_empty() {
            ui.weak(Text::FrameDebugEmpty.plain());
            return;
        }
        let max = capture.events.len() - 1;
        ui.columns(2, |columns| {
            let list = &mut columns[0];
            let id = list.make_persistent_id("frame-debugger-events");
            let mut scroll_to = std::mem::take(&mut self.scroll_selection);
            self.event_focus = Some(id);
            list.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.selected > 0,
                        egui::Button::new(Text::FrameDebugPrevious.plain()),
                    )
                    .on_hover_text(Text::FrameDebugPreviousTip.plain())
                    .clicked()
                {
                    self.selected -= 1;
                    scroll_to = true;
                }
                if ui
                    .add_enabled(
                        self.selected < max,
                        egui::Button::new(Text::FrameDebugNext.plain()),
                    )
                    .on_hover_text(Text::FrameDebugNextTip.plain())
                    .clicked()
                {
                    self.selected += 1;
                    scroll_to = true;
                }
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(80.0, ui.spacing().interact_size.y),
                    egui::Sense::hover(),
                );
                let anchor = ui.interact(rect, id, egui::Sense::click());
                anchor.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        anchor.enabled(),
                        Text::FrameDebugEvents.plain(),
                    )
                });
                let style = ui.style().interact(&anchor);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{} / {}", self.selected + 1, capture.events.len()),
                    egui::TextStyle::Body.resolve(ui.style()),
                    style.fg_stroke.color,
                );
                if anchor.clicked() {
                    anchor.request_focus();
                }
                if anchor.has_focus() {
                    lock_event_keys(ui, id);
                    ui.painter().rect_stroke(
                        rect,
                        0,
                        ui.visuals().selection.stroke,
                        egui::StrokeKind::Inside,
                    );
                }
                anchor.on_hover_text(Text::FrameDebugEventsTip.plain());
                if capture.omitted_events != 0 {
                    ui.weak(format!(
                        "{} {}",
                        capture.omitted_events,
                        Text::FrameDebugOmitted.plain()
                    ));
                }
            });

            let row = list.spacing().interact_size.y;
            let mut scroll = egui::ScrollArea::vertical().id_salt("event-scroll");
            if scroll_to {
                scroll = scroll.vertical_scroll_offset(
                    self.selected.saturating_sub(1) as f32 * (row + list.spacing().item_spacing.y),
                );
            }
            scroll.show_rows(list, row, capture.events.len(), |ui, visible| {
                for index in visible {
                    let event = &capture.events[index];
                    let mesh = event
                        .mesh
                        .as_deref()
                        .map(|id| mesh_name(id).unwrap_or_else(|| id.to_owned()));
                    let text = event_title(event, mesh.as_deref());
                    if ui
                        .add(
                            egui::Button::selectable(
                                index == self.selected,
                                format!("{}   {text}", index + 1),
                            )
                            .truncate(),
                        )
                        .on_hover_text(text)
                        .clicked()
                    {
                        self.selected = index;
                        ui.memory_mut(|memory| memory.request_focus(id));
                        lock_event_keys(ui, id);
                    }
                }
            });
            let detail = &mut columns[1];
            let event = &capture.events[self.selected];
            detail.horizontal(|ui| {
                ui.strong(pass_label(event.pass));
                ui.label(format!("{} × {}", event.size[0], event.size[1]));
                if let Some([x, y, z]) = event.dispatch {
                    ui.label(format!(
                        "{x} × {y} × {z} {}",
                        Text::FrameDebugWorkgroups.plain()
                    ));
                }
                if event.indices != 0 {
                    ui.label(format!(
                        "{} {}",
                        event.indices,
                        Text::FrameDebugIndices.plain()
                    ));
                } else if event.vertices != 0 {
                    ui.label(format!(
                        "{} {}",
                        event.vertices,
                        Text::FrameDebugVertices.plain()
                    ));
                }
                if event.instances != 0 {
                    ui.label(format!(
                        "{} {}",
                        event.instances,
                        Text::FrameDebugInstances.plain()
                    ));
                }
                if !event.materials.is_empty() {
                    let named = event
                        .materials
                        .iter()
                        .map(|material| {
                            material.as_deref().map_or_else(
                                || Text::FrameDebugDefaultMaterial.plain().to_owned(),
                                |id| material_name(id).unwrap_or_else(|| id.to_owned()),
                            )
                        })
                        .collect::<Vec<_>>();
                    let label = if named.len() == 1 && !event.sources_limited {
                        named[0].clone()
                    } else if event.sources_limited {
                        format!("{}+ {}", named.len(), Text::FrameDebugMaterials.plain())
                    } else {
                        format!("{} {}", named.len(), Text::FrameDebugMaterials.plain())
                    };
                    ui.weak(label).on_hover_text(named.join("\n"));
                } else if let Some(texture) = &event.texture {
                    ui.weak(material_name(texture).unwrap_or_else(|| texture.clone()));
                }
                if let Some(owner) = &event.owner {
                    ui.weak(egui::RichText::new(owner.as_ref()))
                        .on_hover_text(owner.as_ref());
                }
            });
            if let Some(image) = &event.image {
                if self
                    .image
                    .as_ref()
                    .is_none_or(|(index, _)| *index != self.selected)
                {
                    let texture = detail.ctx().load_texture(
                        "frame-debugger-result",
                        egui::ColorImage::from_rgba_unmultiplied(
                            image.size.map(|n| n as usize),
                            &image.rgba,
                        ),
                        egui::TextureOptions::LINEAR,
                    );
                    self.image = Some((self.selected, texture));
                }
                let texture = &self.image.as_ref().expect("selected image").1;
                let height = detail.available_height();
                if height.is_finite() && height > 0.0 {
                    let size = texture.size_vec2();
                    let scale = (detail.available_width() / size.x).min(height / size.y);
                    detail.image((texture.id(), size * scale));
                }
            } else {
                self.image = None;
                detail.weak(Text::FrameDebugNoPreview.plain());
            }
        });
    }
}

impl Drop for FrameDebugger {
    fn drop(&mut self) {
        if let Some((request, _)) = &self.request {
            request.cancel();
        }
    }
}

fn lock_event_keys(ui: &egui::Ui, id: egui::Id) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
}

fn pass_label(pass: Pass) -> String {
    let (text, number) = match pass {
        Pass::Brdf => (Text::FrameDebugBrdf, None),
        Pass::Environment { mip, face } => {
            return format!(
                "{} · {} {} · {} {}",
                Text::FrameDebugEnvironment.plain(),
                Text::FrameDebugMip.plain(),
                mip + 1,
                Text::FrameDebugFace.plain(),
                face + 1
            )
        }
        Pass::Shadow => (Text::FrameDebugShadow, None),
        Pass::ShadowCascade(index) => (Text::FrameDebugCascade, Some(index + 1)),
        Pass::LocalShadows => (Text::FrameDebugLocalShadows, None),
        Pass::Cluster => (Text::FrameDebugCluster, None),
        Pass::Color => (Text::FrameDebugColor, None),
        Pass::Selection => (Text::FrameDebugSelection, None),
        Pass::Velocity => (Text::FrameDebugVelocity, None),
        Pass::Occlusion => (Text::FrameDebugOcclusion, None),
        Pass::OcclusionBlur => (Text::FrameDebugOcclusionBlur, None),
        Pass::BloomDown(index) => (Text::FrameDebugBloomDown, Some(index + 1)),
        Pass::BloomUp(index) => (Text::FrameDebugBloomUp, Some(index + 1)),
        Pass::Reflections => (Text::ScenePostReflections, None),
        Pass::LightShafts => (Text::FrameDebugLightShafts, None),
        Pass::Underwater => (Text::FrameDebugUnderwater, None),
        Pass::TemporalAa => (Text::FrameDebugTemporalAa, None),
        Pass::DofPrefilter => (Text::FrameDebugDofPrefilter, None),
        Pass::DofBlur => (Text::FrameDebugDofBlur, None),
        Pass::DofComposite => (Text::FrameDebugDofComposite, None),
        Pass::MotionBlur => (Text::FrameDebugMotionBlur, None),
        Pass::Exposure => (Text::FrameDebugExposure, None),
        Pass::Flares => (Text::FrameDebugFlares, None),
        Pass::Lights2d => (Text::FrameDebugLights2d, None),
        Pass::Composite => (Text::FrameDebugComposite, None),
    };
    number.map_or_else(
        || text.plain().to_owned(),
        |index| format!("{} {index}", text.plain()),
    )
}

fn event_title(event: &Event, mesh: Option<&str>) -> String {
    let text = match event.kind {
        Kind::Pass | Kind::Fullscreen | Kind::Dispatch => return pass_label(event.pass),
        Kind::Clear => Text::FrameDebugClear,
        Kind::Mesh => Text::FrameDebugDraw,
        Kind::Sky => Text::FrameDebugSky,
        Kind::Grid => Text::FrameDebugGrid,
        Kind::Particles => Text::FrameDebugParticles,
        Kind::WorldUi => Text::FrameDebugWorldUi,
    };
    if let Some(mesh) = mesh {
        format!("{} · {} · {mesh}", pass_label(event.pass), text.plain())
    } else {
        format!("{} · {}", pass_label(event.pass), text.plain())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture() -> Capture {
        Capture {
            frame: 42,
            viewport_size: [128, 96],
            render_size: [128, 96],
            samples: 1,
            events: (0..20)
                .map(|index| Event {
                    pass: if index == 19 {
                        Pass::Composite
                    } else {
                        Pass::ShadowCascade(index)
                    },
                    kind: Kind::Pass,
                    size: [128, 96],
                    mesh: None,
                    texture: None,
                    materials: Vec::new(),
                    owner: None,
                    sources_limited: false,
                    indices: 0,
                    vertices: 0,
                    instances: 0,
                    dispatch: None,
                    image: None,
                })
                .collect(),
            omitted_events: 0,
        }
    }

    #[test]
    fn frame_debugger_click_then_home_and_end_follows_virtualized_events() {
        let mut debugger = FrameDebugger::default();
        debugger.install(capture());
        let ctx = egui::Context::default();
        let render = |debugger: &mut FrameDebugger, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 126.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    debugger.handle_keys(ui.ctx());
                    debugger.ui(ui, |_| None, |_| None);
                },
            );
            output.textures_delta.clear();
            output
        };
        render(&mut debugger, Vec::new());
        let last = render(&mut debugger, Vec::new());
        let last_rect = last
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    if text.galley.text().starts_with("20   Final Composite") {
                        let rect = text.visual_bounding_rect().intersect(shape.clip_rect);
                        return rect.is_positive().then_some(rect);
                    }
                }
                None
            })
            .expect("fresh capture scrolls final event into view");
        let pos = last_rect.center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(
            &mut debugger,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        render(&mut debugger, vec![pointer(false)]);
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            debugger.event_focus,
            "click focuses event navigation"
        );
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        render(&mut debugger, vec![key(egui::Key::Home)]);
        assert_eq!(debugger.selected, 0);
        render(&mut debugger, vec![key(egui::Key::ArrowRight)]);
        assert_eq!(debugger.selected, 1);
        render(&mut debugger, vec![key(egui::Key::End)]);
        assert_eq!(debugger.selected, 19);
    }

    #[test]
    fn frame_debugger_changing_scope_or_releasing_cancels_pending_capture() {
        let mut debugger = FrameDebugger::default();
        debugger.install(capture());
        let scope = |revision| Scope {
            revision,
            assets: None,
            play: None,
        };
        debugger.observe(scope(1));
        assert!(debugger.capture.is_some());
        debugger.observe(scope(2));
        assert!(!debugger.active());

        let old = Request::default();
        debugger.request = Some((old.clone(), Instant::now()));
        debugger.release();
        assert!(!old.armed());
        let next = Request::default();
        debugger.request = Some((next.clone(), Instant::now()));
        debugger.observe(scope(3));
        assert!(next.armed(), "recapture starts in the new scope");
    }
}
