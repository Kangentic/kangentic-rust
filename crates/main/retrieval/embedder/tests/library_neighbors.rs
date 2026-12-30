//! Where Windows takes the C++ runtime from that onnxruntime asks for.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use kangentic_retrieval_embedder::embedder::{Device, ModelError, ModelSettings, OnnxModel};
use kangentic_shared_content::retrieval::embedding_models::{EmbeddingDtype, EmbeddingPooling};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows::core::w;

/// The file the C++ runtime of this process was loaded from.
fn loaded_runtime() -> Option<PathBuf> {
    // SAFETY: the name is a constant text that ends in a zero, and nothing here unloads the library.
    let module = unsafe { GetModuleHandleW(w!("msvcp140.dll")) }.ok()?;
    let mut path = [0_u16; 1024];
    // SAFETY: the module is loaded, and the call gets the length of the buffer with it.
    let length = unsafe { GetModuleFileNameW(Some(module), &mut path) };
    Some(PathBuf::from(String::from_utf16_lossy(
        path.get(..length as usize)?,
    )))
}

#[test]
fn the_runtime_beside_the_library_is_the_one_it_gets() {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../node_modules/onnxruntime-node/bin/napi-v6/win32")
        .join(arch)
        .join("onnxruntime.dll");
    let system = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows")).join("System32");
    if !shipped.exists() || !system.join("msvcp140.dll").exists() {
        eprintln!("skipped: onnxruntime or the C++ runtime is not on this computer");
        return;
    }
    assert_eq!(loaded_runtime(), None, "the test itself needs the runtime");

    // It stays when the test ends, because Windows holds a loaded library. The next run takes the same one.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("library-neighbors");
    std::fs::create_dir_all(&folder).expect("a folder");
    let folder = folder.canonicalize().expect("the folder");
    let folder = PathBuf::from(folder.to_string_lossy().replace(r"\\?\", ""));
    std::fs::copy(shipped, folder.join("onnxruntime.dll")).expect("the library");
    for name in [
        "msvcp140.dll",
        "msvcp140_1.dll",
        "vcruntime140.dll",
        "vcruntime140_1.dll",
    ] {
        std::fs::copy(system.join(name), folder.join(name)).expect("the runtime");
    }

    let settings = ModelSettings {
        library_dir: folder.clone(),
        model_dir: folder.join("no-model"),
        dtype: EmbeddingDtype::Q8,
        pooling: EmbeddingPooling::Cls,
    };
    // The second one takes the library that is open already.
    for _ in 0..2 {
        let failed = OnnxModel::open(&settings, Device::Cpu).err();
        assert!(matches!(failed, Some(ModelError::Tokens(_))), "{failed:?}");
    }
    let runtime = loaded_runtime().expect("the runtime");
    assert_eq!(
        runtime.to_string_lossy().to_lowercase(),
        folder.join("msvcp140.dll").to_string_lossy().to_lowercase()
    );
}
