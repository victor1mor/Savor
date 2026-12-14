use savor_auth::{AuthProvider, ProfileManager};
use savor_testkit::TestTempDir;
use std::fs;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn sample_netscape_content() -> &'static str {
    "# Netscape HTTP Cookie File\n\
     # http://curl.haxx.se/rfc/cookie_spec.html\n\
     # This is a generated file! Do not edit.\n\
     \n\
     .example.com\tTRUE\t/\tTRUE\t2147483647\tsession_id\tsecret123\n\
     #HttpOnly_api.example.com\tFALSE\t/api\tFALSE\t2147483647\ttoken\tbearer456\n"
}

fn create_test_file(
    temp_dir: &TestTempDir,
    filename: &str,
    content: &str,
) -> std::io::Result<std::path::PathBuf> {
    let file_path = temp_dir.path().join(filename);
    fs::write(&file_path, content)?;
    Ok(file_path)
}

#[test]
fn test_validate_file_valid_and_invalid() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let manager = ProfileManager::new(temp_dir.path().join("auth_profiles"));

    // Arquivo inexistente
    let non_existent = temp_dir.path().join("missing.txt");
    let err_missing = manager
        .validate_file(&non_existent)
        .err()
        .ok_or("esperado erro ao validar arquivo inexistente")?;
    assert_eq!(err_missing.code.as_str(), "AUTH_FILE_NOT_FOUND");

    // Arquivo válido
    let valid_file = create_test_file(&temp_dir, "valid.txt", sample_netscape_content())?;
    let summary = manager.validate_file(&valid_file)?;
    assert_eq!(summary.parsed_count, 2);
    assert_eq!(summary.expired_count, 0);

    // Arquivo inválido (malformado)
    let invalid_file = create_test_file(
        &temp_dir,
        "invalid.txt",
        "line_without_tabs_invalid_netscape\n",
    )?;
    let err_invalid = manager
        .validate_file(&invalid_file)
        .err()
        .ok_or("esperado erro ao validar arquivo malformado")?;
    assert_eq!(err_invalid.code.as_str(), "AUTH_NETSCAPE_INVALID_LINE");

    Ok(())
}

#[test]
fn test_import_profile_copies_without_modifying_original() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let profiles_dir = temp_dir.path().join("auth_profiles");
    let manager = ProfileManager::new(&profiles_dir);

    let source_path = create_test_file(&temp_dir, "my_cookies.txt", sample_netscape_content())?;
    let source_content_before = fs::read_to_string(&source_path)?;

    let profile = manager.import_profile("personal", &source_path)?;

    assert_eq!(profile.name, "personal");
    assert_eq!(profile.cookie_count, 2);
    assert_eq!(profile.expired_count, 0);
    assert!(profile.file_path.exists());
    assert_eq!(profile.file_path, profiles_dir.join("personal.cookies.txt"));

    // O arquivo de origem NÃO deve ter sido modificado ou movido
    assert!(source_path.exists());
    let source_content_after = fs::read_to_string(&source_path)?;
    assert_eq!(source_content_before, source_content_after);

    Ok(())
}

#[test]
fn test_import_invalid_profile_name_fails() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let manager = ProfileManager::new(temp_dir.path().join("auth_profiles"));
    let source_path = create_test_file(&temp_dir, "my_cookies.txt", sample_netscape_content())?;

    let err_traversal = manager
        .import_profile("../hack", &source_path)
        .err()
        .ok_or("esperado erro ao importar nome com ../")?;
    assert_eq!(err_traversal.code.as_str(), "AUTH_INVALID_PROFILE_NAME");

    let err_empty = manager
        .import_profile("", &source_path)
        .err()
        .ok_or("esperado erro ao importar nome vazio")?;
    assert_eq!(err_empty.code.as_str(), "AUTH_INVALID_PROFILE_NAME");

    Ok(())
}

#[test]
fn test_list_profiles_and_get_profile() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let manager = ProfileManager::new(temp_dir.path().join("auth_profiles"));

    let source1 = create_test_file(&temp_dir, "c1.txt", sample_netscape_content())?;
    let source2 = create_test_file(&temp_dir, "c2.txt", sample_netscape_content())?;

    manager.import_profile("work", &source1)?;
    manager.import_profile("personal", &source2)?;

    let profiles = manager.list_profiles()?;
    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0].name, "personal");
    assert_eq!(profiles[1].name, "work");

    let personal = manager.get_profile("personal")?;
    assert_eq!(personal.name, "personal");
    assert_eq!(personal.cookie_count, 2);

    Ok(())
}

#[test]
fn test_load_profile_auth() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let manager = ProfileManager::new(temp_dir.path().join("auth_profiles"));
    let source = create_test_file(&temp_dir, "cookies.txt", sample_netscape_content())?;

    manager.import_profile("personal", &source)?;

    let auth = manager.load_profile_auth("personal")?;
    assert_eq!(auth.name(), "netscape");
    assert_eq!(auth.cookie_count(), 2);

    let cookies = auth.cookies_for_url("https://example.com/");
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0], "session_id=secret123");

    Ok(())
}

#[test]
fn test_remove_profile() -> TestResult {
    let temp_dir = TestTempDir::new()?;
    let manager = ProfileManager::new(temp_dir.path().join("auth_profiles"));
    let source = create_test_file(&temp_dir, "cookies.txt", sample_netscape_content())?;

    manager.import_profile("temporary", &source)?;
    let initial_list = manager.list_profiles()?;
    assert_eq!(initial_list.len(), 1);

    manager.remove_profile("temporary")?;
    let after_list = manager.list_profiles()?;
    assert_eq!(after_list.len(), 0);

    let err_get = manager
        .get_profile("temporary")
        .err()
        .ok_or("esperado erro ao obter perfil removido")?;
    assert_eq!(err_get.code.as_str(), "AUTH_PROFILE_NOT_FOUND");

    let err_remove = manager
        .remove_profile("temporary")
        .err()
        .ok_or("esperado erro ao remover perfil inexistente")?;
    assert_eq!(err_remove.code.as_str(), "AUTH_PROFILE_NOT_FOUND");

    Ok(())
}
