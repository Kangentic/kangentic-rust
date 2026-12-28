//! The models on this computer.

use std::path::PathBuf;
use std::sync::Arc;

use super::disk::blocking;
use super::download::{DownloadProgress, DownloadableModel, Downloader};
use super::registry::{MODELS, ModelDef, get_model};
use crate::engines::ResolvedModel;
use crate::node_error::NodeError;

/// Gives the folder of a model, by its id: the app's `PATHS.modelDir`.
pub type ModelFolder = Arc<dyn Fn(&str) -> PathBuf + Send + Sync>;

#[derive(Clone)]
pub struct ModelStore {
    downloader: Downloader,
    folder: ModelFolder,
}

impl ModelStore {
    pub fn new(downloader: Downloader, folder: ModelFolder) -> Self {
        Self { downloader, folder }
    }

    /// Whether every file of the model is on the disk.
    pub async fn is_installed(&self, model: &'static ModelDef) -> Result<bool, NodeError> {
        let store = self.clone();
        blocking(move || store.has_every_file(model)).await
    }

    /// The ids of the models that are on the disk.
    pub async fn installed(&self) -> Result<Vec<String>, NodeError> {
        let store = self.clone();
        blocking(move || {
            let installed = MODELS.iter().filter(|model| store.has_every_file(model));
            installed.map(|model| model.id.to_owned()).collect()
        })
        .await
    }

    /// Downloads the model if a file is missing, and says where its files are.
    pub async fn ensure(
        &self,
        model: &'static ModelDef,
        engine_id: &str,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<ResolvedModel, NodeError> {
        if !self.is_installed(model).await? {
            self.downloader
                .download(
                    &DownloadableModel::from(model),
                    &(self.folder)(model.id),
                    on_progress,
                )
                .await?;
        }
        Ok(self.resolve(model, engine_id))
    }

    /// Where the model's files are, there or not.
    pub fn resolve(&self, model: &ModelDef, engine_id: &str) -> ResolvedModel {
        let folder = (self.folder)(model.id);
        let paths = model.files.list.iter().filter_map(|file| {
            let path = folder.join(file.file).to_string_lossy().into_owned();
            Some((file.role?.to_owned(), path))
        });
        ResolvedModel {
            id: model.id.to_owned(),
            engine_id: engine_id.to_owned(),
            kind: model.engine_kind,
            paths: paths.collect(),
        }
    }

    /// Removes a model's files. An id that names no model does nothing.
    pub async fn delete(&self, model_id: &str) -> Result<(), NodeError> {
        let Some(model) = get_model(model_id) else {
            return Ok(());
        };
        let (disk, folder) = (Arc::clone(self.downloader.disk()), (self.folder)(model.id));
        blocking(move || {
            disk.remove_tree(&folder)
                .map_err(|error| NodeError::file(&error, "rm", &folder))
        })
        .await?
    }

    fn has_every_file(&self, model: &ModelDef) -> bool {
        let folder = (self.folder)(model.id);
        let mut files = model.files.list.iter();
        files.all(|file| self.downloader.disk().exists(&folder.join(file.file)))
    }
}
