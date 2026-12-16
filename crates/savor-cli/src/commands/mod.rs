pub mod auth;
pub mod completion;
pub mod config;
pub mod daemon;
pub mod db;
pub mod doctor;
pub mod download;
pub mod extractor;
pub mod formats;
pub mod inspect;
pub mod queue;

fn display_title(resource: &savor_domain::resource::ResolvedResource) -> &str {
    if resource.identity.extractor_id.as_str() == "rumble" {
        "Rumble"
    } else {
        &resource.title
    }
}

pub fn load_config() -> savor_config::Config {
    let result = savor_config::ConfigLoader::new()
        .with_discovered_platform_configs(&savor_config::PlatformPaths::for_current_os(), false)
        .and_then(|loader| loader.with_env_vars(std::env::vars()))
        .and_then(|loader| loader.load());
    result.unwrap_or_else(|error| {
        crate::exit_codes::exit_with_error(crate::exit_codes::INVALID_USAGE, &error.to_string())
    })
}
