//! The `GET /admin/system` route (`routes`) and the Gateway folder list whose
//! drives are measured (`folders`, S-12.10). CPU, memory, disk, and GPU
//! probing live in `gateway-platform`.

mod routes;

use crate::startup::places::Places;
use std::path::PathBuf;

/// The program's own folders whose drives are measured (S-12.10), in
/// order: the models folder, the llama.cpp folder and the download folder
/// beside it, the runtime folder and the logs folder.
pub(crate) fn folders(places: &Places) -> Vec<PathBuf> {
    vec![
        places.models_dir.clone(),
        places.llama_dir.clone(),
        places.llama_work_dir("download"),
        places.runtime_dir.clone(),
        places.logs_dir.clone(),
    ]
}
