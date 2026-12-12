mod archive;
mod core;
mod optifine;

pub use archive::{detect_archive_format, extract_archive};
pub use core::{
    build_http_client, ensure_vanilla_profile, find_forge_json, install_minecraft,
    is_library_allowed, maven_name_to_path, ProgressCallback, ProgressUpdate, FORGE_VERSION,
    MINECRAFT_VERSION,
};
pub use optifine::ensure_optifine;
