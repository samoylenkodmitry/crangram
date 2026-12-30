// The platform Save dialog for the files and photos of messages.

use std::cell::RefCell;

use crangram_client::model::{ExportContent, MediaExport, PhotoDestination};
use cranpose::prelude::{
    SaveDocumentRequest, composable, rememberExportFileLauncher, rememberSaveDocumentLauncher,
    write_all,
};
use cranpose_coroflow::{CollectFlow, Handle, rememberCoroutineScope, rememberHandle};
use cranpose_services::{ShareContent, ShareSheet, local_share_sheet};

use crate::{data::AppServices, widgets::mime_from_file_name};

pub(crate) fn share_photo(sheet: &dyn ShareSheet, file_name: String, bytes: &[u8]) {
    let mime = mime_from_file_name(&file_name);
    if let Err(err) = sheet.share(ShareContent::file(file_name, mime, bytes.to_vec())) {
        log::warn!("Cannot share photo: {err}");
    }
}

// The file has to stay on the disk until the dialog is over, so its handle waits here.
#[derive(Default)]
struct Saved(RefCell<Option<MediaExport>>);

/// Shows the Save dialog for each file that the client gives out.
#[composable]
pub(crate) fn SaveExportedFiles(services: Handle<AppServices>) {
    let sheet = local_share_sheet().current();
    let saved = rememberHandle(Saved::default);
    let scope = rememberCoroutineScope();
    let save_bytes = rememberSaveDocumentLauncher("crangram.export-media", move |result| {
        let (Ok(Some(sink)), Some(export)) = (result, saved.get().0.take()) else {
            return;
        };
        let telegram = services.get().telegram.clone();
        scope.get().launch(async move {
            if !telegram.can_export(&export) {
                return;
            }
            let bytes = match export.content {
                ExportContent::Bytes(bytes) => bytes,
                ExportContent::Gallery(photo, PhotoDestination::Save) => photo.original,
                _ => return,
            };
            if let Err(err) = write_all(&sink, bytes.to_vec()).await {
                log::warn!("failed to write exported media: {err}");
            }
        });
    });
    let save_file = rememberExportFileLauncher("crangram.export-file", move |result| {
        saved.get().0.take();
        if let Err(err) = result {
            log::warn!("failed to export a file: {err}");
        }
    });
    CollectFlow((), services.get().telegram.exports(), move |export| {
        if save_bytes.is_in_flight() || save_file.is_in_flight() {
            log::warn!("a Save dialog is open already");
            return;
        }
        if !services.get().telegram.can_export(&export) {
            return;
        }
        if let ExportContent::Gallery(photo, PhotoDestination::Share) = &export.content {
            share_photo(sheet.as_ref(), export.file_name, &photo.original);
            return;
        }
        let mime = mime_from_file_name(&export.file_name);
        let request = SaveDocumentRequest::new(&export.file_name, mime).with_title("Save file");
        let path = match &export.content {
            ExportContent::Bytes(_) | ExportContent::Gallery(..) => None,
            ExportContent::File(media) => {
                let Some(path) = media.path() else { return };
                Some(path.to_path_buf())
            }
        };
        saved.get().0.replace(Some(export));
        match path {
            Some(path) => save_file.launch_if(path, request, move || {
                let saved = saved.get();
                let pending = saved.0.borrow();
                pending
                    .as_ref()
                    .is_some_and(|export| services.get().telegram.can_export(export))
            }),
            None => save_bytes.launch(request),
        }
    });
}
