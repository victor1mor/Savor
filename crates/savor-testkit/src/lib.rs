#![deny(unsafe_code)]

//! Kit de testes, fixtures, mocks de servidor e utilitários de integração.

pub mod clock;
pub mod fakes;
pub mod harness;
pub mod http_server;
pub mod temp_dir;
pub mod tracing_test;

pub use clock::FakeClock;
pub use fakes::{
    FakeDownloader, FakeExtractor, FakeJavaScriptRuntime, FakeJobRepository, FakeMediaBackend,
};
pub use http_server::{MockHttpResponse, MockHttpServer};
pub use temp_dir::TestTempDir;
pub use tracing_test::{BufferWriter, TracingTestHarness};
