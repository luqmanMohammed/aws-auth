pub mod eks;
pub mod sso;

use aws_config::AppName;
use aws_smithy_runtime_api::client::result::SdkError;
use aws_smithy_runtime_api::http::Response;
use std::sync::LazyLock;
use tokio::runtime::Runtime;

pub const APP_NAME: &str = "aws-auth";

pub type ApiResult<O, E> = Result<O, Box<SdkError<E, Response>>>;

fn app_name() -> AppName {
    AppName::new(APP_NAME).expect("Const app name should be valid")
}

/// Shared by every client for the life of the process. The worker keeps hyper's pooled
/// connections alive while the caller blocks on a request.
static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("Tokio runtime should build, it fails only when the OS refuses a thread or file descriptor")
});

fn runtime() -> &'static Runtime {
    &RUNTIME
}
