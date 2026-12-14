use crate::{cli::DaemonAction, exit_codes};

pub async fn execute(_action: DaemonAction, _json: bool) {
    exit_codes::exit_with_error(exit_codes::INVALID_USAGE, "Service control is not connected here. Run the savor-daemon executable; use the platform service manager for lifecycle control.");
}
