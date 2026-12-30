//! Detection over a made-up computer, and the names against recordings of the original.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::DictationHardwareProfileGpu as Gpu;
use kangentic_transcription::engines::BoxFuture;
use kangentic_transcription::hardware::{
    Computer, HardwareDetector, Processors, SystemComputer, clean_gl_renderer, processor_name,
    windows_card_name,
};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn names_are_cleaned_as_in_the_original() {
    for case in cases("processor-name") {
        case.assert_returns(&processor_name(&case.argument::<String>(0)));
    }
    for case in cases("clean-gl-renderer") {
        case.assert_returns(&clean_gl_renderer(&case.argument::<String>(0)));
    }
    for case in cases("windows-card-name") {
        // A run that failed gives no names at all, which the detector handles.
        let printed = case.argument::<Option<String>>(0);
        case.assert_returns(&printed.and_then(|names| windows_card_name(&names, case.argument(1))));
    }
}

/// A strong computer with 32 processors.
pub struct Made {
    platform: &'static str,
    vendors: Option<Vec<u32>>,
    flags: Option<&'static str>,
    printed: Option<&'static str>,
    renderer: Option<&'static str>,
    runs: Mutex<Vec<String>>,
    asked_for_vendors: AtomicU32,
}

impl Made {
    pub fn new(platform: &'static str) -> Self {
        Self {
            platform,
            vendors: None,
            flags: None,
            printed: None,
            renderer: None,
            runs: Mutex::default(),
            asked_for_vendors: AtomicU32::new(0),
        }
    }
}

impl Computer for Made {
    fn platform(&self) -> String {
        self.platform.to_owned()
    }

    fn arch(&self) -> String {
        "x64".to_owned()
    }

    fn processors(&self) -> Processors {
        Processors {
            count: 32,
            model: "Intel(R) Core(TM) i9  ".to_owned(),
        }
    }

    fn total_memory_bytes(&self) -> u64 {
        66_185_031_680
    }

    fn processor_flags(&self) -> Option<String> {
        self.flags.map(str::to_owned)
    }

    fn graphics_vendors(&self) -> Option<Vec<u32>> {
        self.asked_for_vendors.fetch_add(1, Ordering::Relaxed);
        self.vendors.clone()
    }

    fn run(
        &self,
        program: &'static str,
        arguments: &'static [&'static str],
        limit: Duration,
    ) -> BoxFuture<Option<String>> {
        let line = format!("{program} {} ({} s)", arguments.join(" "), limit.as_secs());
        self.runs.lock().unwrap().push(line);
        let printed = self.printed.map(str::to_owned);
        Box::pin(async move { printed })
    }

    fn gl_renderer(&self) -> BoxFuture<Option<String>> {
        let renderer = self.renderer.map(str::to_owned);
        Box::pin(async move { renderer })
    }
}

async fn graphics(computer: Made) -> (Gpu, Option<String>) {
    let profile = HardwareDetector::new(Arc::new(computer)).detect().await;
    (profile.gpu, profile.gpu_description)
}

fn described(gpu: Gpu, description: &str) -> (Gpu, Option<String>) {
    (gpu, Some(description.to_owned()))
}

#[tokio::test]
async fn a_windows_computer_is_read_and_its_cards_are_asked_for_once() {
    let computer = Arc::new(Made {
        vendors: Some(vec![0x1002, 0x10de]),
        printed: Some("AMD Radeon(TM) Graphics\r\nNVIDIA GeForce RTX 5090\r\n"),
        ..Made::new("win32")
    });
    let detector = HardwareDetector::new(Arc::clone(&computer) as Arc<dyn Computer>);

    let (profile, again) = tokio::join!(detector.detect(), detector.detect());

    assert_eq!(profile, again);
    assert_eq!(profile.cpu_model, "Intel Core i9");
    assert_eq!(profile.cpu_cores, 32.0);
    assert_eq!(profile.total_ram_gb, 61.6);
    assert!(!profile.has_avx2);
    assert_eq!(profile.gpu, Gpu::Cuda);
    assert_eq!(
        profile.gpu_description.as_deref(),
        Some("NVIDIA GeForce RTX 5090 (CUDA)")
    );
    assert_eq!(
        (profile.platform.as_str(), profile.arch.as_str()),
        ("win32", "x64")
    );
    assert_eq!(computer.asked_for_vendors.load(Ordering::Relaxed), 1);
    assert_eq!(
        *computer.runs.lock().unwrap(),
        [
            "powershell -NoProfile -NonInteractive -Command Get-CimInstance Win32_VideoController | \
             Select-Object -ExpandProperty Name (5 s)"
        ]
    );
}

#[tokio::test]
async fn the_vendor_decides_the_kind() {
    let with = |vendors: Option<Vec<u32>>| {
        graphics(Made {
            vendors,
            printed: Some("Some card\r\n"),
            ..Made::new("win32")
        })
    };
    for vendor in [0x1002, 0x8086, 0x1414] {
        assert_eq!(
            with(Some(vec![vendor])).await,
            described(Gpu::None, "Some card")
        );
    }
    assert_eq!(
        with(Some(vec![0x5143])).await,
        described(Gpu::Unknown, "Some card")
    );
    assert_eq!(
        with(Some(vec![])).await,
        described(Gpu::Unknown, "Some card")
    );
    assert_eq!(with(None).await, described(Gpu::Unknown, "Some card"));
}

#[tokio::test]
async fn a_card_with_no_name_is_named_by_what_it_can_do() {
    let nvidia = |printed| Made {
        vendors: Some(vec![0x10de]),
        printed,
        ..Made::new("win32")
    };
    assert_eq!(
        graphics(nvidia(None)).await,
        described(Gpu::Cuda, "NVIDIA (CUDA)")
    );
    assert_eq!(
        graphics(nvidia(Some("NVIDIA Cuda card"))).await,
        described(Gpu::Cuda, "NVIDIA Cuda card")
    );
    let intel = Made {
        vendors: Some(vec![0x8086]),
        ..Made::new("win32")
    };
    assert_eq!(graphics(intel).await, (Gpu::None, None));
    assert_eq!(
        graphics(Made::new("darwin")).await,
        described(Gpu::Metal, "Apple (Metal)")
    );
}

#[tokio::test]
async fn elsewhere_the_graphics_driver_names_the_card() {
    let mac = Made {
        renderer: Some("ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)"),
        ..Made::new("darwin")
    };
    assert_eq!(
        graphics(mac).await,
        described(
            Gpu::Metal,
            "ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version"
        )
    );
    let linux = Made {
        vendors: Some(vec![0x10de]),
        renderer: Some("NVIDIA GeForce RTX 5090/PCIe/SSE2"),
        ..Made::new("linux")
    };
    assert_eq!(
        graphics(linux).await,
        described(Gpu::Cuda, "NVIDIA GeForce RTX 5090/PCIe/SSE2 (CUDA)")
    );
}

#[tokio::test]
async fn avx2_is_a_whole_word_among_the_flags() {
    for (flags, expected) in [
        ("flags : sse avx2 bmi", true),
        ("flags : avx avx2x avx_2", false),
    ] {
        let computer = Made {
            flags: Some(flags),
            ..Made::new("linux")
        };
        let profile = HardwareDetector::new(Arc::new(computer)).detect().await;
        assert_eq!(profile.has_avx2, expected, "{flags}");
    }
}

#[test]
fn this_computer_can_be_read() {
    let computer = SystemComputer {
        run_program: Arc::new(|_, _, _| Box::pin(async { None })),
    };
    let processors = computer.processors();
    println!(
        "{} {} {processors:?} {} bytes, cards {:x?}",
        computer.platform(),
        computer.arch(),
        computer.total_memory_bytes(),
        computer.graphics_vendors(),
    );
    assert!(processors.count > 0);
    assert!(!processors.model.is_empty());
    assert!(computer.total_memory_bytes() > 0);
}

/// Windows names its cards through a program of its own, and a Mac with Intel's processor names none.
///
/// On Linux the answer is the card of this computer when NVIDIA's driver runs it, and none otherwise, so no
/// value is right on every computer. The tests of `system.rs` hold how the driver's file is read.
#[tokio::test]
async fn a_graphics_driver_is_asked_for_a_name_only_where_one_writes_it() {
    let computer = SystemComputer {
        run_program: Arc::new(|_, _, _| Box::pin(async { None })),
    };
    let name = computer.gl_renderer().await;
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(name.unwrap().starts_with("ANGLE (Apple, "));
    } else if !cfg!(target_os = "linux") {
        assert_eq!(name, None);
    }
}
