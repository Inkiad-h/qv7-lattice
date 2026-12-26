//! What happens when the user presses something.
use crate::shell::Shell;
use crate::state::*;
use gpui::Context;
use rules::Item;

impl Shell {
    pub fn read_apps(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub fn open_app(&mut self, id: &str, cx: &mut Context<Self>) {
        self.apps.open = Some(Details { id: id.into(), ..Default::default() });
        cx.notify();
    }

    pub fn switch_start(&mut self, _id: &str, _number: usize, _on: bool, _cx: &mut Context<Self>) {}
    pub fn change_app(&mut self, _id: &str, _cx: &mut Context<Self>) {}
    pub fn open_folder_of(&mut self, _id: &str, _cx: &mut Context<Self>) {}
    pub fn install_again(&mut self, _id: &str, _cx: &mut Context<Self>) {}
    pub fn copy_details(&mut self, _id: &str, _cx: &mut Context<Self>) {}
    pub fn uninstall(&mut self, _ids: Vec<String>, _cx: &mut Context<Self>) {}
    pub fn look_for_older(&mut self, _cx: &mut Context<Self>) {}
    pub fn open_waiting(&mut self, _number: usize, _cx: &mut Context<Self>) {}
    pub fn undo(&mut self, _number: u64, _cx: &mut Context<Self>) {}
    pub fn undo_last(&mut self, _cx: &mut Context<Self>) {}
    pub fn undo_section(&mut self, _section: usize, _cx: &mut Context<Self>) {}
    pub fn forget_entry(&mut self, _number: u64, _cx: &mut Context<Self>) {}
    pub fn delete_for_good(&mut self, _numbers: Vec<u64>, _cx: &mut Context<Self>) {}
    pub fn stop(&mut self, _cx: &mut Context<Self>) {}
    pub fn remove_ticked(&mut self, _section: Option<usize>, _cx: &mut Context<Self>) {}
    pub fn keep_all(&mut self, cx: &mut Context<Self>) {
        self.leave_flow(cx);
    }
    pub fn try_removal_again(&mut self, _cx: &mut Context<Self>) {}
    pub fn try_uninstall_again(&mut self, _cx: &mut Context<Self>) {}
    pub fn remove_without_uninstaller(&mut self, _cx: &mut Context<Self>) {}
    pub fn remove_at_restart(&mut self, _cx: &mut Context<Self>) {}
    pub fn restart_now(&mut self, _cx: &mut Context<Self>) {}
    pub fn show_item(&mut self, _item: &Item, _cx: &mut Context<Self>) {}

    pub fn leave_flow(&mut self, cx: &mut Context<Self>) {
        let from = self.flow.take().map_or(Route::Apps, |f| f.from);
        self.back.pop();
        self.route = from;
        self.over = None;
        cx.notify();
    }

    pub fn settings_changed(&mut self, cx: &mut Context<Self>) {
        self.use_theme(cx);
        cx.notify();
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.route = Route::Apps;
        cx.notify();
    }
}
