#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;


#[test]
fn test_ports_and_adapters_architecture_rules() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let crates_dir = manifest_dir.join("crates");

    assert!(
        crates_dir.exists(),
        "A pasta crates/ deve existir na raiz do workspace"
    );

    let entries = fs::read_dir(&crates_dir).expect("Falha ao ler diretório crates");
    let mut dep_graph: HashMap<String, Vec<String>> = HashMap::new();

    for entry in entries {
        let entry = entry.expect("Falha ao ler entrada de diretório");
        let path = entry.path();
        if path.is_dir() {
            let cargo_toml = path.join("Cargo.toml");
            if cargo_toml.exists() {
                let crate_name = path
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string();
                let content = fs::read_to_string(&cargo_toml)
                    .unwrap_or_else(|_| panic!("Falha ao ler {:?}", cargo_toml));

                let mut deps = Vec::new();
                if let Some(dep_idx) = content.find("[dependencies]") {
                    let dep_block = &content[dep_idx..];
                    let end_idx = dep_block[14..]
                        .find('[')
                        .map(|i| i + 14)
                        .unwrap_or(dep_block.len());
                    let block = &dep_block[..end_idx];

                    for line in block.lines() {
                        let line = line.trim();
                        if line.starts_with("savor-") && line.contains('=') {
                            let dep_name = line.split('=').next().unwrap().trim().to_string();
                            deps.push(dep_name);
                        }
                    }
                }
                dep_graph.insert(crate_name, deps);
            }
        }
    }

    // Regra 1: savor-domain não pode depender de nenhum adapter ou camada superior
    if let Some(domain_deps) = dep_graph.get("savor-domain") {
        let forbidden = vec![
            "savor-net",
            "savor-storage",
            "savor-media",
            "savor-js",
            "savor-auth",
            "savor-download",
            "savor-config",
            "savor-extractors",
            "savor-plugin-host",
            "savor-core",
            "savor-cli",
            "savor-daemon",
            "savor-testkit",
        ];
        for f in forbidden {
            assert!(
                !domain_deps.contains(&f.to_string()),
                "VIOLAÇÃO DE ARQUITETURA: savor-domain não pode depender de {}",
                f
            );
        }
    } else {
        panic!("Crate savor-domain não encontrado no workspace");
    }

    // Regra 2: CLI e daemon dependem do core, NUNCA do storage diretamente
    for bin_crate in &["savor-cli", "savor-daemon"] {
        if let Some(bin_deps) = dep_graph.get(*bin_crate) {
            assert!(
                !bin_deps.contains(&"savor-storage".to_string()),
                "VIOLAÇÃO DE ARQUITETURA: {} não pode depender de savor-storage diretamente",
                bin_crate
            );
        }
    }

    // Regra 3: savor-extractors depende apenas do SDK e modelo de domínio
    if let Some(ext_deps) = dep_graph.get("savor-extractors") {
        assert!(
            !ext_deps.contains(&"savor-core".to_string()),
            "VIOLAÇÃO DE ARQUITETURA: savor-extractors não pode depender de savor-core"
        );
        assert!(
            !ext_deps.contains(&"savor-storage".to_string()),
            "VIOLAÇÃO DE ARQUITETURA: savor-extractors não pode depender de savor-storage"
        );
    }

    // Regra 4: Garantir ausência de ciclos no grafo de dependências (DAG)
    fn check_cycle(
        node: &str,
        graph: &HashMap<String, Vec<String>>,
        visited: &mut HashSet<String>,
        rec_stack: &mut HashSet<String>,
    ) -> bool {
        visited.insert(node.to_string());
        rec_stack.insert(node.to_string());

        if let Some(neighbors) = graph.get(node) {
            for neighbor in neighbors {
                if !visited.contains(neighbor) {
                    if check_cycle(neighbor, graph, visited, rec_stack) {
                        return true;
                    }
                } else if rec_stack.contains(neighbor) {
                    return true;
                }
            }
        }

        rec_stack.remove(node);
        false
    }

    let mut visited = HashSet::new();
    let mut rec_stack = HashSet::new();

    for node in dep_graph.keys() {
        if !visited.contains(node) {
            assert!(
                !check_cycle(node, &dep_graph, &mut visited, &mut rec_stack),
                "CICLO DETECTADO NO GRAFO DE DEPENDÊNCIAS DO SAVOR a partir de {}",
                node
            );
        }
    }
}
