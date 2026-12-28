//! The model files on this computer (`embedding-model.ts`, `embedding-runtime-support.ts`).

use std::path::PathBuf;
use std::sync::Arc;

use kangentic_config::outside::Later;
use kangentic_retrieval_index::app::Caught;
use kangentic_retrieval_index::retrieval_service::{
    DownloadProgress, EmbeddingModels, OnDownloadProgress,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingModelDef, embedding_model_files,
};
use kangentic_shared_content::retrieval::embedding_runtime::is_embedding_runtime_supported;
use kangentic_transcription::models::{DownloadFile, DownloadableModel, Downloader, ModelDisk};

/// The models in one folder.
pub struct ModelsOnDisk {
    disk: Arc<dyn ModelDisk>,
    downloader: Downloader,
    /// `embedding_models_dir`
    models_dir: PathBuf,
    is_supported: bool,
}

impl ModelsOnDisk {
    /// `platform` and `arch` are the names Node gives them, such as `darwin` and `x64`. The downloader is the one
    /// the speech models use.
    pub fn new(
        disk: Arc<dyn ModelDisk>,
        downloader: Downloader,
        models_dir: PathBuf,
        platform: &str,
        arch: &str,
    ) -> Self {
        Self {
            disk,
            downloader,
            models_dir,
            is_supported: is_embedding_runtime_supported(platform, arch),
        }
    }
}

impl EmbeddingModels for ModelsOnDisk {
    fn is_supported(&self) -> bool {
        self.is_supported
    }

    fn is_present(&self, model: &EmbeddingModelDef) -> bool {
        embedding_model_files(model)
            .iter()
            .all(|file| self.disk.exists(&self.models_dir.join(&file.file)))
    }

    fn download(
        &self,
        model: &'static EmbeddingModelDef,
        on_progress: OnDownloadProgress,
    ) -> Later<Result<(), Caught>> {
        let files = embedding_model_files(model)
            .into_iter()
            .map(|file| DownloadFile {
                url: file.url,
                file: file.file,
            });
        let wanted = DownloadableModel {
            files: files.collect(),
            approx_size_mb: model.approx_size_mb.into(),
        };
        let (downloader, folder) = (self.downloader.clone(), self.models_dir.clone());
        Box::pin(async move {
            let tell = move |progress: kangentic_transcription::models::DownloadProgress| {
                on_progress(DownloadProgress {
                    downloaded_bytes: progress.downloaded_bytes,
                    total_bytes: progress.total_bytes,
                });
            };
            downloader
                .download(&wanted, &folder, &tell)
                .await
                .map_err(|error| Box::new(CaughtError::from(&error)))
        })
    }
}
