//! The speech models: which there are, and getting them onto the disk.

mod disk;
mod download;
mod http;
pub mod registry;
mod store;

pub use disk::{ModelDisk, SystemDisk};
pub(crate) use download::mebibytes;
pub use download::{DownloadFile, DownloadProgress, DownloadableModel, Downloader};
pub use http::{DownloadHttp, HttpAnswer, HttpBody, NextBytes, NodeHttp};
pub use store::{ModelFolder, ModelStore};
