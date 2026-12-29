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
struct Saved(RefCell<Option<ExportContent>>);

/// Shows the Save dialog for each file that the client gives out.
#[composable]
pub(crate) fn SaveExportedFiles(services: Handle<AppServices>) {
    let sheet = local_share_sheet().current();
    let saved = rememberHandle(Saved::default);
    let scope = rememberCoroutineScope();
    let save_bytes = rememberSaveDocumentLauncher("crangram.export-media", move |result| {
        let content = saved.get().0.take();
        let (Ok(Some(sink)), Some(content)) = (result, content) else {
            return;
        };
        let bytes = match content {
            ExportContent::Bytes(bytes) => bytes,
            ExportContent::Gallery(photo, PhotoDestination::Save)
                if services.get().telegram.can_export_photo(&photo) =>
            {
                photo.original
            }
            _ => return,
        };
        scope.get().launch(async move {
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
        let MediaExport { file_name, content } = export;
        if let ExportContent::Gallery(photo, destination) = &content {
            if !services.get().telegram.can_export_photo(photo) {
                return;
            }
            if *destination == PhotoDestination::Share {
                share_photo(sheet.as_ref(), file_name, &photo.original);
                return;
            }
        }
        let mime = mime_from_file_name(&file_name);
        let request = SaveDocumentRequest::new(file_name, mime).with_title("Save file");
        let path = match &content {
            ExportContent::Bytes(_) | ExportContent::Gallery(..) => None,
            ExportContent::File(media) => media.path().map(std::path::Path::to_path_buf),
        };
        saved.get().0.replace(Some(content));
        match path {
            Some(path) => save_file.launch(path, request),
            None => save_bytes.launch(request),
        }
    });
}
