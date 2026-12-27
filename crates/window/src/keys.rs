//! What the keyboard does anywhere in the large window. What a control does with a
//! key itself never comes here.
use crate::shell::{Shell, Width};
use crate::state::*;
use gpui::{Context, KeystrokeEvent, Window};

impl Shell {
    pub fn watch_keys(&mut self, cx: &mut Context<Self>) {
        cx.observe_keystrokes(|this, event, window, cx| this.key(event, window, cx)).detach();
    }

    fn key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A question that is open has the keyboard for itself.
        if event.action.is_some() || self.route == Route::Welcome || self.over.is_some() {
            return;
        }
        let is_writing = event.context_stack.iter().any(|c| c.contains("Input"));
        let (key, held) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        if held.platform || held.function {
            return;
        }
        match (key, held.control, held.alt, held.shift) {
            ("f", true, false, false) => {
                if Self::width(window) == Width::Narrow && self.route != Route::Flow {
                    self.go(Route::Apps, cx);
                }
                self.find_text(cx);
            }
            ("f5", false, false, false) => self.read_apps_and_count(true, cx),
            ("left", false, true, false) => self.go_back(cx),
            ("escape", false, false, false) if self.route == Route::Apps && self.apps.is_choosing => self.choose_several(false, cx),
            _ if is_writing => {}
            ("backspace", false, false, false) => self.go_back(cx),
            ("delete", false, false, false) if self.route == Route::Apps => {
                if self.apps.is_choosing {
                    if !self.apps.picked.is_empty() && self.apps.view != View::Updates {
                        self.show_over(Some(Over::ConfirmSeveral), cx);
                    }
                } else if self.apps.open.is_some() {
                    self.show_over(Some(Over::ConfirmUninstall), cx);
                }
            }
            ("a", true, false, false) => self.tick_all(cx),
            ("c", true, false, false) if self.route == Route::Apps => {
                if let Some(id) = self.apps.open.as_ref().map(|o| o.id.clone()) {
                    self.copy_details(&id, cx);
                }
            }
            ("z", true, false, false) => match self.route {
                Route::Flow if self.flow.as_ref().is_some_and(|f| matches!(f.stage, Stage::Done { .. } | Stage::SomeStayed { .. })) => self.undo_last(cx),
                Route::History => {
                    if let Some(number) = self.history.iter().filter(|p| p.fate == Fate::Kept).map(|p| p.number).max() {
                        self.undo(number, cx);
                    }
                }
                _ => {}
            },
            (_, false, false, _) if matches!(self.route, Route::Apps | Route::Leftovers | Route::History | Route::Backup | Route::Settings | Route::About) => {
                let written = event.keystroke.key_char.as_deref().filter(|c| c.chars().all(char::is_alphanumeric) && !c.is_empty());
                if let Some(written) = written {
                    let needle = written.to_string().into();
                    self.go(Route::Apps, cx);
                    self.apps.needle = needle;
                    self.find_text(cx);
                }
            }
            _ => {}
        }
    }

    /// Puts the cursor into the search.
    fn find_text(&mut self, cx: &mut Context<Self>) {
        self.wants_search.set(true);
        cx.notify();
    }

    /// Ticks everything there is a box for, except what the user must look at first.
    fn tick_all(&mut self, cx: &mut Context<Self>) {
        if self.route == Route::Apps && self.apps.is_choosing {
            let shown = self.shown_apps();
            self.apps.picked.extend(shown.into_iter().map(|a| a.id));
        } else if let Some(flow) = self.flow.as_mut().filter(|f| self.route == Route::Flow && f.stage == Stage::Review) {
            let Flow { choice, sections, gone, .. } = flow;
            let there = sections.iter().enumerate().filter(|(i, _)| !gone.contains_key(i));
            there.flat_map(|(_, s)| &s.safe).flat_map(|g| &g.lines).for_each(|l| choice.set(l, true));
        }
        cx.notify();
    }
}
