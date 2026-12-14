#![deny(unsafe_code)]

//! Gerenciamento de autenticação anônima e parser Netscape cookie.

pub mod anonymous;
pub mod jar;
pub mod netscape;
pub mod profile;
pub mod provider;
pub mod tester;

pub use anonymous::AnonymousAuth;
pub use jar::CookieJar;
pub use netscape::{
    NetscapeCookie, NetscapeCookieAuth, NetscapeCookieParseResult, NetscapeCookieParseSummary,
    NetscapeCookieParser,
};
pub use profile::{AuthProfile, ProfileManager};
pub use provider::{AuthMode, AuthProvider};
pub use tester::{AuthRedactionVerifier, AuthTestResult, AuthTester};
