use super::PROGRAM;
use super::Places;
use super::ask;
use super::cuda_version;
use super::generations;
use super::program_on;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::time::Duration;
const PLAIN: &str = "\
Sat Nov 21 20:00:00 2026
+-----------------------------------------------------------------------------------------+
| NVIDIA-SMI 560.94                 Driver Version: 560.94         CUDA Version: 12.6     |
|-----------------------------------------+------------------------+----------------------+
| GPU  Name                  Driver-Model | Bus-Id          Disp.A | Volatile Uncorr. ECC |
";

#[test]
fn s13_5_nvidia_smi_gives_generations_and_cuda_version() {
    assert_eq!(generations("8.6\n12.0\r\n"), ["8.6", "12.0"]);
    assert_eq!(
        generations("No devices were found\n\n[N/A]\n8.\n.6\n7.5"),
        ["7.5"]
    );
    assert_eq!(cuda_version(PLAIN), Some((12, 6)));
    assert_eq!(cuda_version("CUDA Version: 13.1.2"), Some((13, 1)));
    assert_eq!(cuda_version("CUDA Driver Version:   11.8"), Some((11, 8)));
    // The first one counts.
    assert_eq!(
        cuda_version("CUDA Version: 12.4\nCUDA Version: 13.0"),
        Some((12, 4))
    );
    assert_eq!(cuda_version("Driver Version: 560.94"), None);
    assert_eq!(cuda_version("CUDA Version: N/A"), None);
    assert_eq!(cuda_version(""), None);
}

#[test]
fn s12_3_s13_5_the_program_is_the_variable_then_path_then_windows_places() {
    let dir = Scratch::new("nvidia-smi-places");
    let on_path = dir.join("bin");
    let program_files = dir.join("pf");
    let system_root = dir.join("win");
    let nvsmi = program_files.join("NVIDIA Corporation").join("NVSMI");
    let system32 = system_root.join("System32");
    for folder in [&on_path, &nvsmi, &system32] {
        fs::create_dir_all(folder).unwrap();
    }
    let mut places = Places {
        variable: Some(OsString::from(dir.join("missing.exe"))),
        path: Some(std::env::join_paths([dir.join("empty"), on_path.clone()]).unwrap()),
        program_files: Some(program_files.into_os_string()),
        system_root: Some(system_root.into_os_string()),
    };
    // The variable wins even when nothing is there.
    assert_eq!(program_on(&places, true), Some(dir.join("missing.exe")));
    places.variable = Some(OsString::new());
    assert_eq!(program_on(&places, true), None);
    fs::write(system32.join(PROGRAM), b"").unwrap();
    assert_eq!(program_on(&places, true), Some(system32.join(PROGRAM)));
    assert_eq!(program_on(&places, false), None);
    fs::write(nvsmi.join(PROGRAM), b"").unwrap();
    assert_eq!(program_on(&places, true), Some(nvsmi.join(PROGRAM)));
    fs::write(on_path.join(PROGRAM), b"").unwrap();
    assert_eq!(program_on(&places, true), Some(on_path.join(PROGRAM)));
    assert_eq!(program_on(&places, false), Some(on_path.join(PROGRAM)));
}

#[test]
fn s13_5_s12_3_a_missing_nvidia_smi_answers_nothing() {
    let dir = Scratch::new("nvidia-smi-missing");
    let missing = dir.join(PROGRAM);
    assert_eq!(
        ask(&missing, &super::GENERATIONS, Duration::from_secs(5)),
        None
    );
}

#[test]
fn s23_4_nvidia_smi_gives_each_cards_identifier_driver_and_generation() {
    let output = "GPU-1111aaaa-0000, 580.97, 8.6\r\n\
                  No devices were found\n\
                  GPU-2222bbbb-0000, [N/A], 12.0\n";
    assert_eq!(
        super::cards(output),
        [
            super::NvidiaCard {
                uuid: "GPU-1111aaaa-0000".to_owned(),
                driver: Some(580),
                kind: "8.6".to_owned(),
            },
            super::NvidiaCard {
                uuid: "GPU-2222bbbb-0000".to_owned(),
                driver: None,
                kind: "12.0".to_owned(),
            },
        ]
    );
    assert_eq!(super::cards(""), []);
}

#[test]
fn s23_4_nvidia_smi_gives_each_mig_slice_with_its_card() {
    let output = "\
GPU 0: NVIDIA A100-SXM4-40GB (UUID: GPU-1111aaaa-0000)
  MIG 1g.5gb      Device  0: (UUID: MIG-aaaa-0001)
  MIG 1g.5gb      Device  1: (UUID: MIG-aaaa-0002)
GPU 1: NVIDIA RTX 4090 (UUID: GPU-2222bbbb-0000)
GPU 2: NVIDIA A100-SXM4-40GB (UUID: GPU-3333cccc-0000)
  MIG 3g.20gb     Device  0: (UUID: MIG-cccc-0001)
";
    let pair = |slice: &str, card: &str| super::NvidiaMigSlice {
        slice_uuid: slice.to_owned(),
        card_uuid: card.to_owned(),
    };
    assert_eq!(
        super::slices(output),
        [
            pair("MIG-aaaa-0001", "GPU-1111aaaa-0000"),
            pair("MIG-aaaa-0002", "GPU-1111aaaa-0000"),
            pair("MIG-cccc-0001", "GPU-3333cccc-0000"),
        ]
    );
    // A slice before any card belongs to none.
    assert_eq!(super::slices("  MIG 1g.5gb Device 0: (UUID: MIG-x)\n"), []);
}
