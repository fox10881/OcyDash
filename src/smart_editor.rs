//! Editor-only smart theme controls. Page selection is local unless explicitly pinned.
use super::*;
use crate::theme::smart::{Metric, Smart, Switch};
use egui::{Button, ComboBox, DragValue, ScrollArea, TextEdit};

#[derive(Default, Clone, Copy, PartialEq)]
enum Tab {
    #[default]
    Pages,
    Conditions,
    Test,
}

#[derive(Default)]
pub(super) struct PageEditor {
    pub(super) edit: u32,
    pub(super) open: bool,
    pub(super) pin: bool,
    pub(super) live: Switch,
    tab: Tab,
    confirm: Option<Action>,
    simulated: [u8; 2],
    test: Switch,
    elapsed: u64,
    origin: Option<Instant>,
    message: String,
}
#[derive(Clone, Copy)]
enum Action {
    Select(u32),
    New,
    Duplicate,
    Delete(u32),
    Home(u32),
    Move(usize, usize),
    AddRule(Metric),
    RemoveRule(u32),
    Export,
    Import(usize),
    Start,
    Convert,
}

impl PageEditor {
    pub(super) fn restore(&mut self, t: &Theme) {
        if let Some(s) = &t.smart {
            if s.page(self.edit).is_none() {
                self.edit = 0;
            }
            self.live.sync(s);
            self.test = Switch::default();
            self.origin = None;
            self.elapsed = 0;
            self.confirm = None;
        } else {
            *self = Self::default();
        }
    }
}

impl EditorApp {
    pub(super) fn smart_starter(&mut self) {
        let mut t = crate::pulse::starter(self.theme.rotation);
        t.name = Theme::unique_name(&t.name);
        self.replace_theme(t, String::new());
        self.mark_dirty();
        self.status = "Pulse • Four editable pages. Save to keep this theme.".into();
    }
    fn select_page(&mut self, id: u32) {
        self.pages.edit = id;
        self.selected = None;
        self.drag_mode = None;
        self.dirty_render = true;
        if self.pages.pin {
            self.last_preview = Instant::now() - Duration::from_secs(2);
        }
    }
    pub(super) fn page_strip(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.theme.smart else { return };
        let mut pick = self.pages.edit;
        let mut toggle = false;
        ui.horizontal(|ui|{
            let width=ui.available_width();
            ComboBox::from_id_salt("editing_page")
                .width((width-136.).clamp(122.,181.)).truncate()
                .selected_text(RichText::new(format!("Edit  •  {}",s.label(pick))).color(ACCENT))
                .show_ui(ui,|ui|{
                    ui.selectable_value(&mut pick,0,format!("Home  •  {}",s.label(0)));
                    for (i,page) in s.pages.iter().enumerate(){
                        ui.selectable_value(&mut pick,page.id,format!("{}   {}",i+1,s.label(page.id)));
                    }
                }).response.on_hover_text("Choose a page to edit. Automatic switching continues on the LCD.");
            toggle=ui.checkbox(&mut self.pages.pin,"Pin to LCD").on_hover_text("Temporarily show this page on the device. Saving or closing restores automatic switching.").changed();
            if width>415. {
                let msg=if self.pages.pin {"Pinned".into()} else {format!("Auto • {}",s.label(self.pages.live.winner(s)))};
                ui.add(egui::Label::new(RichText::new(msg).small().color(if self.pages.pin{WARNING}else{MUTED})).truncate())
                    .on_hover_text("Estimated from the editor's live readings");
            }
        });
        if toggle {
            self.last_preview = Instant::now() - Duration::from_secs(2);
            if !self.pages.pin && !self.dirty_save {
                self.discard_preview();
            }
        }
        if pick != self.pages.edit {
            self.select_page(pick);
        }
    }

    pub(super) fn smart_dialog(&mut self, ctx: &egui::Context) {
        let mut action = None;
        let mut changed = false;
        let mut close = false;
        let editor = &mut self.pages;
        let response=dialog("smart_pages").show(ctx,|ui|{
            let smart=self.theme.smart.as_deref_mut();
            ui.set_width(if smart.is_some(){774.0}else{510.0});
            ui.horizontal(|ui|{
                title(ui,"\u{e81e}","Smart pages");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    close=ui.add(tool("\u{e711}")).on_hover_text("Close").clicked();
                });
            });
            ui.separator();
            let Some(s)=smart else {
                ui.heading("Start with Pulse");
                ui.weak("Four ready-to-edit pages with automatic CPU and GPU switching. Your current theme stays separate.");
                ui.add_space(3.);
                if ui.add(primary("Create Pulse theme")).clicked(){action=Some(Action::Start);}
                section(ui,"Use this layout");
                ui.weak("Keep this design as Home in a new smart copy. Add a second page with the same widgets and a shared background.");
                if ui.button("Create smart copy").clicked(){action=Some(Action::Convert);}
                return;
            };
            ui.horizontal(|ui|{
                for (tab,title) in [(Tab::Pages,"Pages"),(Tab::Conditions,"Conditions"),(Tab::Test,"Test rules")]{
                    if option(ui,editor.tab==tab,title,96.){editor.tab=tab;editor.confirm=None;editor.message.clear();}
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    ui.weak(format!("{} pages   /   {} conditions",s.pages.len()+1,s.rules.len()));
                });
            });
            ui.add_space(4.);
            ui.allocate_ui(egui::vec2(774.,325.),|ui|{
                ui.set_min_height(325.);
                if let Some(confirm)=editor.confirm {
                    let message=match confirm {
                        Action::Delete(id)=>format!("Delete “{}” and all its widgets?",s.label(id)),
                        Action::RemoveRule(id)=>format!("Remove condition #{id} from {} pages? A page without conditions is manual only.",s.pages.iter().filter(|p|p.rules.contains(&id)).count()),
                        Action::Home(id)=>format!("Make “{}” Home? The previous Home layout takes its place and inherits its conditions.",s.label(id)),
                        _=>return,
                    };
                    ui.add_space(45.);
                    ui.heading("Confirm change");
                    ui.label(message);
                    ui.horizontal(|ui|{
                        if ui.button("Cancel").clicked(){editor.confirm=None;}
                        if ui.add(Button::new(RichText::new("Confirm").color(WARNING))).clicked(){action=editor.confirm.take();}
                    });
                    return;
                }
                match editor.tab {
                    Tab::Pages=>page_list(ui,s,editor,&self.theme_files,&mut action,&mut changed),
                    Tab::Conditions=>conditions(ui,s,editor,&self.sample,&mut action,&mut changed),
                    Tab::Test=>simulation(ui,s,editor,&mut action),
                }
            });
            ui.separator();
            ui.horizontal(|ui|{
                if ui.add(primary("Done")).clicked(){close=true;}
                let hint=if editor.message.is_empty(){"Pages share one background. Save the theme to keep changes."}else{&editor.message};
                ui.add(egui::Label::new(RichText::new(hint).color(MUTED)).truncate()).on_hover_text(hint);
            });
        });
        if close || response.should_close() {
            self.pages.open = false;
            self.pages.confirm = None;
            self.pages.message.clear();
        }
        if changed {
            self.rules_edited();
        }
        if let Some(action) = action {
            self.page_action(action);
        }
    }

    fn rules_edited(&mut self) {
        if let Some(s) = &self.theme.smart {
            self.pages.live.sync(s);
            self.pages.test.sync(s);
        }
        self.mark_dirty();
    }

    fn page_action(&mut self, action: Action) {
        self.pages.message.clear();
        let current = self.pages.edit;
        let mut select = current;
        match action {
            Action::Select(id) => {
                self.select_page(id);
                return;
            }
            Action::Start => {
                self.pages.open = false;
                if self.dirty_save {
                    self.pending = Some(PendingAction::SmartStarter);
                } else {
                    self.smart_starter();
                }
                return;
            }
            Action::Convert => {
                self.theme.name = Theme::unique_name(&format!("{} Smart", self.theme.name));
                let mut s = Smart::new();
                select = s.add("Performance".into(), self.theme.widgets.clone(), vec![1, 2]);
                s.pages[0].any = true;
                self.theme.smart = Some(Box::new(s));
                self.pages.tab = Tab::Pages;
            }
            Action::Home(id) => {
                self.theme.make_home(id);
                select = 0;
            }
            Action::Export => {
                let Some(s) = &self.theme.smart else { return };
                let name = Theme::unique_name(&format!("{} {}", self.theme.name, s.label(current)));
                let mut copy = self.theme.page_copy(current, name);
                self.pages.message = match copy.save() {
                    Ok(_) => {
                        self.theme_files = list_themes();
                        format!("Saved {} as a single-page theme", copy.name)
                    }
                    Err(e) => format!("Export failed: {e}"),
                };
                return;
            }
            Action::Duplicate | Action::New | Action::Import(_) => {
                let Some(s) = &self.theme.smart else { return };
                let (name, widgets) = match action {
                    Action::Duplicate => (
                        format!("{} copy", s.label(current)),
                        self.theme.layout(current).to_vec(),
                    ),
                    Action::Import(i) => {
                        let Some(t) = self.theme_files.get(i).and_then(Theme::load) else {
                            self.pages.message = "Could not load that theme".into();
                            return;
                        };
                        (t.name, t.widgets)
                    }
                    _ => (format!("Page {}", s.pages.len() + 2), vec![]),
                };
                select = self
                    .theme
                    .smart
                    .as_mut()
                    .unwrap()
                    .add(name, widgets, vec![]);
                self.pages.message =
                    "Choose conditions for automatic switching, or leave this page manual.".into();
            }
            _ => {
                let Some(s) = &mut self.theme.smart else {
                    return;
                };
                match action {
                    Action::Delete(id) => {
                        s.pages.retain(|p| p.id != id);
                        select = 0;
                    }
                    Action::Move(a, b) if a < s.pages.len() && b < s.pages.len() => {
                        let item = s.pages.remove(a);
                        s.pages.insert(b, item);
                    }
                    Action::Move(..) => return,
                    Action::RemoveRule(id) => s.remove_rule(id),
                    Action::AddRule(metric) => {
                        s.add_rule(metric);
                    }
                    _ => unreachable!(),
                }
            }
        }
        // A structural edit is a distinct undo action even after typing.
        self.last_mutation = Instant::now() - Duration::from_secs(1);
        self.rules_edited();
        self.select_page(select);
    }
}

fn page_list(
    ui: &mut egui::Ui,
    s: &mut Smart,
    editor: &mut PageEditor,
    files: &[PathBuf],
    action: &mut Option<Action>,
    changed: &mut bool,
) {
    let id = editor.edit;
    ui.horizontal_top(|ui|{
        ui.allocate_ui_with_layout(egui::vec2(270.,322.),egui::Layout::top_down(egui::Align::Min),|ui|{
            ui.set_width(270.);
            ui.horizontal(|ui|{
                if ui.button("+ Page").clicked(){*action=Some(Action::New);}
                if ui.button("Duplicate").clicked(){*action=Some(Action::Duplicate);}
                ui.menu_button("Import",|ui|{
                    ui.weak("Copy Home widgets only");
                    ScrollArea::vertical().max_height(197.).show(ui,|ui|{
                        if files.is_empty(){ui.weak("No saved themes");}
                        for (i,file) in files.iter().enumerate(){
                            if ui.button(file_stem(file)).clicked(){*action=Some(Action::Import(i));ui.close();}
                        }
                    });
                });
            });
            ui.weak("Priority • first matching page wins");
            ScrollArea::vertical().id_salt("page_list").max_height(250.).auto_shrink([false,false]).show(ui,|ui|{
                ui.spacing_mut().item_spacing=egui::vec2(3.,4.);
                ui.spacing_mut().button_padding.x=6.;
                for (i,p) in s.pages.iter().enumerate(){
                    ui.push_id(p.id,|ui|ui.horizontal(|ui|{
                        let label=format!("{}   {}",i+1,p.name);
                        let row=ui.add_sized([184.,30.],Button::selectable(id==p.id,label)
                            .sense(egui::Sense::click_and_drag()).truncate())
                            .on_hover_text(format!("{} • drag to reorder",p.name));
                        row.dnd_set_drag_payload(i);
                        if let Some(from)=row.dnd_hover_payload::<usize>() && *from!=i {
                            let y=if *from<i {row.rect.bottom()}else{row.rect.top()};
                            ui.painter().hline(row.rect.x_range(),y,(2.,ACCENT));
                            if row.dnd_release_payload::<usize>().is_some(){*action=Some(Action::Move(*from,i));}
                        }
                        if row.clicked(){
                            *action=Some(Action::Select(p.id));
                        }
                        if ui.add_enabled(i>0,tool("\u{e70e}")).on_hover_text("Raise priority").clicked(){*action=Some(Action::Move(i,i-1));}
                        if ui.add_enabled(i+1<s.pages.len(),tool("\u{e70d}")).on_hover_text("Lower priority").clicked(){*action=Some(Action::Move(i,i+1));}
                    }));
                }
                ui.separator();
                if ui.add_sized([248.,30.],Button::selectable(id==0,format!("Fallback  •  {}",s.home)).truncate()).clicked(){*action=Some(Action::Select(0));}
            });
        });
        ui.separator();
        ui.allocate_ui_with_layout(egui::vec2(468.,320.),egui::Layout::top_down(egui::Align::Min),|ui|{
            ui.set_width(468.);
            ui.horizontal(|ui|{
                let name=if id==0 {&mut s.home} else {&mut s.pages.iter_mut().find(|p|p.id==id).unwrap().name};
                *changed|=ui.add(TextEdit::singleline(name).id_salt(("page_name",id)).hint_text("Page name").desired_width(195.).char_limit(64)).changed();
                if ui.button("Edit layout").clicked(){editor.open=false;}
                if ui.button("Export copy").on_hover_text("Save this page as a new single-page theme now").clicked(){*action=Some(Action::Export);}
            });
            if id==0 {
                section(ui,"Home");
                ui.weak("Shown on startup and whenever no page matches. To change Home, choose another page and select Make Home.");
                return;
            }
            let index=s.pages.iter().position(|p|p.id==id).unwrap();
            let (earlier,rest)=s.pages.split_at_mut(index);
            let p=&mut rest[0];
            ui.horizontal(|ui|{
                ui.label("Show when");
                *changed|=ui.selectable_value(&mut p.any,false,"All (AND)").changed();
                *changed|=ui.selectable_value(&mut p.any,true,"Any (OR)").changed();
                if ui.button("Edit conditions").clicked(){editor.tab=Tab::Conditions;}
            });
            ScrollArea::vertical().id_salt(("links",id)).max_height(133.).auto_shrink([false,false]).show(ui,|ui|{
                for r in &s.rules {
                    let mut enabled=p.rules.contains(&r.id);
                    let label=format!("#{}   {} load     ≥ {}% for {}s     /     ≤ {}% for {}s",r.id,r.metric.label(),r.enter,r.on,r.exit,r.off);
                    if ui.checkbox(&mut enabled,label).changed(){
                        if enabled{p.rules.push(r.id);}else{p.rules.retain(|x|*x!=r.id);}
                        *changed=true;
                    }
                }
                if s.rules.is_empty(){ui.weak("Add a CPU or GPU condition first.");}
            });
            if p.rules.is_empty(){ui.colored_label(WARNING,"Manual only • select a condition to switch automatically.");}
            else if earlier.iter().any(|q|shadows(q,p)){
                ui.colored_label(WARNING,"A higher page always matches first. Raise this page.");
            }else{ui.weak("Adjust thresholds and delays in Conditions.");}
            ui.separator();
            ui.horizontal(|ui|{
                if ui.button("Make Home").clicked(){editor.confirm=Some(Action::Home(id));}
                if ui.button(RichText::new("Delete page").color(DANGER)).clicked(){editor.confirm=Some(Action::Delete(id));}
            });
        });
    });
}

fn shadows(a: &crate::theme::smart::Page, b: &crate::theme::smart::Page) -> bool {
    if a.rules.is_empty() || b.rules.is_empty() {
        return false;
    }
    match (a.any, b.any) {
        (true, true) => b.rules.iter().all(|r| a.rules.contains(r)),
        (true, false) => a.rules.iter().any(|r| b.rules.contains(r)),
        (false, false) => a.rules.iter().all(|r| b.rules.contains(r)),
        (false, true) => a.rules.len() == 1 && b.rules == a.rules,
    }
}

fn conditions(
    ui: &mut egui::Ui,
    s: &mut Smart,
    editor: &mut PageEditor,
    sample: &SysSample,
    action: &mut Option<Action>,
    changed: &mut bool,
) {
    ui.horizontal(|ui| {
        for metric in [Metric::Cpu, Metric::Gpu] {
            if ui.button(format!("+ {} load", metric.label())).clicked() {
                *action = Some(Action::AddRule(metric));
            }
        }
        ui.weak("Shared by linked pages • uses automatic sensor readings");
    });
    let values = sample.smart_loads();
    ScrollArea::vertical()
        .id_salt("conditions")
        .max_height(278.)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for r in &mut s.rules {
                ui.push_id(r.id, |ui| {
                    panel(TOOLBAR, 12, 8).corner_radius(8).show(ui, |ui| {
                        ui.set_width(710.);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("#{}", r.id)).heading().color(ACCENT));
                            ComboBox::from_id_salt("metric")
                                .selected_text(format!("{} load", r.metric.label()))
                                .show_ui(ui, |ui| {
                                    for m in [Metric::Cpu, Metric::Gpu] {
                                        *changed |= ui
                                            .selectable_value(
                                                &mut r.metric,
                                                m,
                                                format!("{} load", m.label()),
                                            )
                                            .changed();
                                    }
                                });
                            let live = values[r.metric.index()];
                            ui.label(
                                live.map_or_else(|| "Unavailable".into(), |v| format!("{v:.1}%")),
                            );
                            if live.is_some() {
                                ui.weak(editor.live.status(r.id));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(tool(TRASH))
                                        .on_hover_text("Remove condition")
                                        .clicked()
                                    {
                                        editor.confirm = Some(Action::RemoveRule(r.id));
                                    }
                                    ui.weak(format!(
                                        "Linked pages  {}",
                                        s.pages.iter().filter(|p| p.rules.contains(&r.id)).count()
                                    ));
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Enter at ≥");
                            *changed |= ui
                                .add(
                                    DragValue::new(&mut r.enter)
                                        .range(r.exit + 1..=100)
                                        .suffix("%"),
                                )
                                .changed();
                            ui.label("for");
                            *changed |= ui
                                .add(DragValue::new(&mut r.on).range(0..=u16::MAX).suffix(" s"))
                                .changed();
                            ui.add_space(14.);
                            ui.separator();
                            ui.label("Exit at ≤");
                            *changed |= ui
                                .add(
                                    DragValue::new(&mut r.exit)
                                        .range(0..=r.enter - 1)
                                        .suffix("%"),
                                )
                                .changed();
                            ui.label("for");
                            *changed |= ui
                                .add(DragValue::new(&mut r.off).range(0..=u16::MAX).suffix(" s"))
                                .changed();
                        });
                    });
                });
            }
        });
}

fn simulation(ui: &mut egui::Ui, s: &Smart, editor: &mut PageEditor, action: &mut Option<Action>) {
    ui.weak("Local simulation only. Each time step holds the selected loads steady. The LCD keeps using live sensors.");
    let mut changed = editor.origin.is_none();
    let origin = *editor.origin.get_or_insert_with(Instant::now);
    let mut step = 0;
    ui.horizontal(|ui| {
        for (i, name) in ["CPU", "GPU"].iter().enumerate() {
            ui.label(*name);
            ui.spacing_mut().slider_width = 180.;
            changed |= ui
                .add(egui::Slider::new(&mut editor.simulated[i], 0..=100).suffix("%"))
                .changed();
        }
    });
    ui.horizontal(|ui| {
        for n in [1, 5, 10, 20, 60] {
            if ui.button(format!("+ {n}s")).clicked() {
                step = n;
            }
        }
        if ui.button("Reset timers").clicked() {
            editor.test = Switch::default();
            editor.elapsed = 0;
            changed = true;
        }
        ui.weak(format!("Elapsed  {} s", editor.elapsed + step));
    });
    // Sample once per simulated second so short spikes, stale data and
    // exit delays have exactly the same semantics as in the service.
    if changed || step != 0 {
        let readings = editor.simulated.map(|v| Some(v as f64));
        for n in editor.elapsed..=editor.elapsed + step {
            editor
                .test
                .update(s, origin + Duration::from_secs(n), readings);
        }
        editor.elapsed += step;
    }
    let page = editor.test.winner(s);
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("View layout").clicked() {
            *action = Some(Action::Select(page));
            editor.open = false;
        }
        ui.add(
            egui::Label::new(
                RichText::new(format!("Selected  •  {}", s.label(page)))
                    .heading()
                    .color(ACCENT),
            )
            .truncate(),
        );
    });
    ScrollArea::vertical().max_height(128.).show(ui, |ui| {
        for r in &s.rules {
            ui.label(format!(
                "#{}   {} load    •    {}",
                r.id,
                r.metric.label(),
                editor.test.status(r.id)
            ));
        }
    });
}
