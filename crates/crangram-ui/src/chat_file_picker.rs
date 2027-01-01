//! Drafts with multiple attachment slots must keep the original slot until the
//! system chooser and the content reader have both completed.
use std::rc::Rc;

use cranpose::prelude::{
    FilePickerOptions, MutableState, composable, remember, rememberMutableStateOf,
    rememberOpenFileLauncher,
};
use cranpose_coroflow::{Handle, rememberCoroutineScope};
use cranpose_services::OpenFileLauncher;

use crate::{
    data::{IncomingFile, PickerAccess},
    presentation::ChatViewModel,
};

#[derive(Clone)]
pub(crate) struct ChatFilePicker<T: Copy + Eq + 'static> {
    vm: Handle<ChatViewModel>,
    access: Option<PickerAccess>,
    request: MutableState<Option<T>>,
    launcher: OpenFileLauncher,
}

impl<T: Copy + Eq + 'static> ChatFilePicker<T> {
    pub(crate) fn choose(&self, slot: T, options: FilePickerOptions) {
        if !self.ready() || self.launcher.is_in_flight() {
            return;
        }
        self.request.set(Some(slot));
        self.launcher.launch(options);
    }

    pub(crate) fn pending(&self) -> Option<T> {
        self.request.get()
    }

    pub(crate) fn ready(&self) -> bool {
        self.request.get_non_reactive().is_none()
            && self
                .access
                .as_ref()
                .is_some_and(|access| self.vm.get().file_access_current(access))
    }
}

#[composable]
pub(crate) fn rememberChatFilePicker<T: Copy + Eq + 'static>(
    key: &'static str,
    fallback_name: &'static str,
    vm: Handle<ChatViewModel>,
    on_result: impl Fn(T, Result<IncomingFile, &'static str>) + 'static,
) -> ChatFilePicker<T> {
    let request = rememberMutableStateOf(|| None::<T>);
    let access = remember(move || vm.get().file_access()).with(Clone::clone);
    let original = access.clone();
    let scope = Rc::downgrade(&rememberCoroutineScope().get());
    let deliver = Rc::new(on_result);
    let launcher = rememberOpenFileLauncher(key, move |picked| {
        // A native picker can complete after the entire dialog has gone away.
        let Some(scope) = scope.upgrade() else { return };
        let Some(slot) = request.get_non_reactive() else {
            return;
        };
        let model = vm.get();
        let Some(access) = original
            .clone()
            .filter(|access| model.file_access_current(access))
        else {
            request.set(None);
            return;
        };
        let handle = match picked {
            Ok(Some(handle)) => handle,
            Ok(None) => {
                request.set(None);
                return;
            }
            Err(_) => {
                request.set(None);
                deliver(slot, Err("Could not open this file. Choose it again."));
                return;
            }
        };
        let deliver = Rc::clone(&deliver);
        scope.launch(async move {
            let result =
                IncomingFile::picked(handle, fallback_name, || model.file_unlocked(&access)).await;
            request.set(None);
            if model.file_access_current(&access) {
                deliver(slot, result);
            }
        });
    });
    ChatFilePicker {
        vm,
        access,
        request,
        launcher,
    }
}
