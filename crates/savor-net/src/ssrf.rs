#![deny(unsafe_code)]

//! Módulo de proteção contra Server-Side Request Forgery (SSRF) no Savor.
//!
//! Permite validar URLs de requisições e redirecionamentos, bloqueando acesso a
//! faixas de IP privadas, loopback, link-local, metadados de nuvem e esquemas não suportados,
//! com suporte a exceções configuráveis por CIDR, host e porta.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use url::Url;

use savor_domain::errors::{SavorError, SavorResult};

/// Política de proteção contra SSRF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrfPolicy {
    /// Se a validação de SSRF está ativada.
    pub enabled: bool,
    /// Se conexões para endereços IP privados/loopback/link-local são permitidas.
    pub allow_private_ips: bool,
    /// Lista de CIDRs explicitamente permitidos (ex: "10.1.0.0/16").
    pub allowed_cidrs: Vec<String>,
    /// Lista de CIDRs explicitamente bloqueados (ex: "192.168.1.0/24").
    pub blocked_cidrs: Vec<String>,
    /// Lista de nomes de host explicitamente permitidos (ex: "localhost", "internal.domain.com").
    pub allowed_hosts: Vec<String>,
    /// Lista de nomes de host explicitamente bloqueados (ex: "metadata.google.internal").
    pub blocked_hosts: Vec<String>,
    /// Lista de portas permitidas (se vazia, todas as portas 80/443 ou não bloqueadas são aceitas).
    pub allowed_ports: Vec<u16>,
    /// Lista de portas explicitamente bloqueadas (ex: 22, 25, 3306, 6379).
    pub blocked_ports: Vec<u16>,
}

impl Default for SsrfPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_private_ips: false,
            allowed_cidrs: Vec::new(),
            blocked_cidrs: Vec::new(),
            allowed_hosts: Vec::new(),
            blocked_hosts: Vec::new(),
            allowed_ports: Vec::new(),
            blocked_ports: vec![21, 22, 23, 25, 110, 143, 3306, 5432, 6379, 11211, 27017],
        }
    }
}

impl SsrfPolicy {
    /// Cria uma política de SSRF desativada (neutra/permissiva).
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            allow_private_ips: true,
            allowed_cidrs: Vec::new(),
            blocked_cidrs: Vec::new(),
            allowed_hosts: Vec::new(),
            blocked_hosts: Vec::new(),
            allowed_ports: Vec::new(),
            blocked_ports: Vec::new(),
        }
    }

    /// Habilita ou desabilita a permissão para IPs privados.
    pub fn with_allow_private_ips(mut self, allow: bool) -> Self {
        self.allow_private_ips = allow;
        self
    }

    /// Adiciona um CIDR à lista de permitidos.
    pub fn with_allowed_cidr(mut self, cidr: impl Into<String>) -> Self {
        self.allowed_cidrs.push(cidr.into());
        self
    }

    /// Adiciona um CIDR à lista de bloqueados.
    pub fn with_blocked_cidr(mut self, cidr: impl Into<String>) -> Self {
        self.blocked_cidrs.push(cidr.into());
        self
    }

    /// Adiciona um host à lista de permitidos.
    pub fn with_allowed_host(mut self, host: impl Into<String>) -> Self {
        self.allowed_hosts.push(host.into().to_lowercase());
        self
    }

    /// Adiciona um host à lista de bloqueados.
    pub fn with_blocked_host(mut self, host: impl Into<String>) -> Self {
        self.blocked_hosts.push(host.into().to_lowercase());
        self
    }

    /// Adiciona uma porta à lista de permitidas.
    pub fn with_allowed_port(mut self, port: u16) -> Self {
        self.allowed_ports.push(port);
        self
    }

    /// Adiciona uma porta à lista de bloqueadas.
    pub fn with_blocked_port(mut self, port: u16) -> Self {
        self.blocked_ports.push(port);
        self
    }

    /// Valida uma URL contra a política SSRF.
    pub fn validate_url(&self, url_str: &str) -> SavorResult<()> {
        if !self.enabled {
            return Ok(());
        }

        let parsed_url = Url::parse(url_str).map_err(|e| {
            SavorError::input(
                "INVALID_URL",
                format!("Falha ao processar URL para validação SSRF: {e}"),
            )
        })?;

        // 1. Esquema suportado (apenas http e https)
        let scheme = parsed_url.scheme().to_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!(
                    "Esquema de URL '{scheme}' não é permitido pela política SSRF (somente http/https)"
                ),
            )
            .with_retryable(false));
        }

        // 2. Validação de porta
        let port = parsed_url.port_or_known_default().unwrap_or(80);
        if self.blocked_ports.contains(&port) {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!("A porta {port} é explicitamente bloqueada pela política SSRF"),
            )
            .with_retryable(false));
        }
        if !self.allowed_ports.is_empty() && !self.allowed_ports.contains(&port) {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!("A porta {port} não está na lista de portas permitidas"),
            )
            .with_retryable(false));
        }

        // 3. Validação de host / IP
        let host_str = match parsed_url.host_str() {
            Some(h) => h.to_lowercase(),
            None => {
                return Err(SavorError::input(
                    "INVALID_URL_HOST",
                    "A URL de requisição não possui um nome de host válido",
                ));
            }
        };

        // Verificação rápida de hosts bloqueados/permitidos por string
        if self.is_host_explicitly_blocked(&host_str) {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!("O host '{host_str}' está explicitamente bloqueado pela política SSRF"),
            )
            .with_retryable(false));
        }

        if self.is_host_explicitly_allowed(&host_str) {
            return Ok(());
        }

        // Se o host for um IP literal (ex: "127.0.0.1", "[::1]", "169.254.169.254")
        if let Ok(ip) = host_str
            .trim_matches('[')
            .trim_matches(']')
            .parse::<IpAddr>()
        {
            return self.validate_ip(ip);
        }

        // Bloqueio preventivo de hostnames comuns de loopback/metadados
        if (!self.allow_private_ips)
            && (host_str == "localhost"
                || host_str.ends_with(".localhost")
                || host_str.ends_with(".local")
                || host_str.ends_with(".internal"))
        {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!("Acesso ao host local/interno '{host_str}' é bloqueado por SSRF"),
            )
            .with_retryable(false));
        }

        Ok(())
    }

    /// Valida um IP específico contra regras privadas e CIDRs.
    pub fn validate_ip(&self, ip: IpAddr) -> SavorResult<()> {
        let ip_str = ip.to_string();

        // 1. Checar CIDRs explicitamente bloqueados
        for cidr_str in &self.blocked_cidrs {
            if cidr_contains_ip(cidr_str, ip) {
                return Err(SavorError::network(
                    "SSRF_BLOCKED",
                    format!("O IP {ip_str} corresponde ao CIDR bloqueado '{cidr_str}'"),
                )
                .with_retryable(false));
            }
        }

        // 2. Checar CIDRs explicitamente permitidos
        for cidr_str in &self.allowed_cidrs {
            if cidr_contains_ip(cidr_str, ip) {
                return Ok(());
            }
        }

        // 3. Checar se IP é privado / restrito
        if !self.allow_private_ips && is_private_or_restricted_ip(ip) {
            return Err(SavorError::network(
                "SSRF_BLOCKED",
                format!("Endereço IP reservado/privado {ip_str} é bloqueado por SSRF"),
            )
            .with_retryable(false));
        }

        Ok(())
    }

    fn is_host_explicitly_blocked(&self, host: &str) -> bool {
        self.blocked_hosts
            .iter()
            .any(|h| match_host_pattern(h, host))
    }

    fn is_host_explicitly_allowed(&self, host: &str) -> bool {
        self.allowed_hosts
            .iter()
            .any(|h| match_host_pattern(h, host))
    }
}

/// Verifica se um padrão de host (ex: "*.example.com" ou "example.com") corresponde ao host fornecido.
fn match_host_pattern(pattern: &str, host: &str) -> bool {
    let p = pattern.to_lowercase();
    let h = host.to_lowercase();

    if p == h {
        return true;
    }

    if let Some(suffix) = p.strip_prefix("*.") {
        if h.ends_with(suffix)
            && h.len() > suffix.len()
            && h.as_bytes()[h.len() - suffix.len() - 1] == b'.'
        {
            return true;
        }
    }

    false
}

/// Verifica se um IP é reservado, privado, loopback, link-local ou multicast.
pub fn is_private_or_restricted_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ipv4) => is_private_ipv4(ipv4),
        IpAddr::V6(ipv6) => {
            if let Some(ipv4) = ipv6.to_ipv4_mapped() {
                is_private_ipv4(ipv4)
            } else {
                is_private_ipv6(ipv6)
            }
        }
    }
}

/// Verifica se um IPv4 é privado ou reservado (RFC 1918, RFC 3927, RFC 1122, RFC 5737, RFC 2544, RFC 6598, etc.).
fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();

    // 127.0.0.0/8 (Loopback)
    if octets[0] == 127 {
        return true;
    }
    // 10.0.0.0/8 (Private RFC 1918)
    if octets[0] == 10 {
        return true;
    }
    // 172.16.0.0/12 (Private RFC 1918)
    if octets[0] == 172 && (16..=31).contains(&octets[1]) {
        return true;
    }
    // 192.168.0.0/16 (Private RFC 1918)
    if octets[0] == 192 && octets[1] == 168 {
        return true;
    }
    // 169.254.0.0/16 (Link-Local / Cloud Metadata RFC 3927)
    if octets[0] == 169 && octets[1] == 254 {
        return true;
    }
    // 0.0.0.0/8 (This network / Broadcast)
    if octets[0] == 0 {
        return true;
    }
    // 100.64.0.0/10 (Shared Address Space / CGNAT RFC 6598)
    if octets[0] == 100 && (64..=127).contains(&octets[1]) {
        return true;
    }
    // 192.0.0.0/24 (IETF Protocol Assignments)
    if octets[0] == 192 && octets[1] == 0 && octets[2] == 0 {
        return true;
    }
    // 192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24 (Documentation TEST-NET)
    if (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
        || (octets[0] == 198 && octets[1] == 51 && octets[2] == 100)
        || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113)
    {
        return true;
    }
    // 198.18.0.0/15 (Benchmarking)
    if octets[0] == 198 && (18..=19).contains(&octets[1]) {
        return true;
    }
    // 224.0.0.0/4 (Multicast) & 240.0.0.0/4 (Reserved)
    if octets[0] >= 224 {
        return true;
    }

    false
}

/// Verifica se um IPv6 é privado ou reservado (RFC 4193, RFC 4291, etc.).
fn is_private_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();

    // ::1/128 (Loopback)
    if ip.is_loopback() {
        return true;
    }
    // ::/128 (Unspecified)
    if ip.is_unspecified() {
        return true;
    }
    // fc00::/7 (Unique Local Address RFC 4193)
    if (segments[0] & 0xfe00) == 0xfc00 {
        return true;
    }
    // fe80::/10 (Link-Local RFC 4291)
    if (segments[0] & 0xffc0) == 0xfe80 {
        return true;
    }
    // ff00::/8 (Multicast)
    if (segments[0] & 0xff00) == 0xff00 {
        return true;
    }
    // 2001:db8::/32 (Documentation)
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return true;
    }

    false
}

/// Verifica se uma string CIDR (ex: "10.0.0.0/8" ou "192.168.1.1/32") contém o IP informado.
fn cidr_contains_ip(cidr_str: &str, ip: IpAddr) -> bool {
    let parts: Vec<&str> = cidr_str.trim().split('/').collect();
    if parts.is_empty() {
        return false;
    }

    let mask_bits: u8 = if parts.len() > 1 {
        match parts[1].parse() {
            Ok(b) => b,
            Err(_) => return false,
        }
    } else {
        match ip {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        }
    };

    match (parts[0].parse::<IpAddr>(), ip) {
        (Ok(IpAddr::V4(net_v4)), IpAddr::V4(target_v4)) => {
            if mask_bits > 32 {
                return false;
            }
            let net_u32 = u32::from(net_v4);
            let target_u32 = u32::from(target_v4);
            let shift = 32 - mask_bits;
            if shift == 32 {
                true
            } else {
                (net_u32 >> shift) == (target_u32 >> shift)
            }
        }
        (Ok(IpAddr::V6(net_v6)), IpAddr::V6(target_v6)) => {
            if mask_bits > 128 {
                return false;
            }
            let net_u128 = u128::from(net_v6);
            let target_u128 = u128::from(target_v6);
            let shift = 128 - mask_bits;
            if shift == 128 {
                true
            } else {
                (net_u128 >> shift) == (target_u128 >> shift)
            }
        }
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn test_is_private_ipv4() {
        assert!(is_private_or_restricted_ip("127.0.0.1".parse().unwrap()));
        assert!(is_private_or_restricted_ip("10.0.0.1".parse().unwrap()));
        assert!(is_private_or_restricted_ip("172.16.0.1".parse().unwrap()));
        assert!(is_private_or_restricted_ip(
            "172.31.255.255".parse().unwrap()
        ));
        assert!(is_private_or_restricted_ip(
            "192.168.1.100".parse().unwrap()
        ));
        assert!(is_private_or_restricted_ip(
            "169.254.169.254".parse().unwrap()
        ));
        assert!(is_private_or_restricted_ip("0.0.0.0".parse().unwrap()));

        // Public IPs
        assert!(!is_private_or_restricted_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_private_or_restricted_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_private_or_restricted_ip(
            "93.184.216.34".parse().unwrap()
        ));
    }

    #[test]
    fn test_is_private_ipv6() {
        assert!(is_private_or_restricted_ip("::1".parse().unwrap()));
        assert!(is_private_or_restricted_ip("fc00::1".parse().unwrap()));
        assert!(is_private_or_restricted_ip("fe80::1".parse().unwrap()));

        // Public IPv6
        assert!(!is_private_or_restricted_ip(
            "2606:4700:4700::1111".parse().unwrap()
        ));
    }

    #[test]
    fn test_ssrf_policy_defaults() {
        let policy = SsrfPolicy::default();
        assert!(policy.validate_url("https://example.com/video.mp4").is_ok());
        assert!(policy.validate_url("http://127.0.0.1/secret").is_err());
        assert!(policy
            .validate_url("http://169.254.169.254/latest/meta-data/")
            .is_err());
        assert!(policy.validate_url("http://localhost/admin").is_err());
        assert!(policy.validate_url("ftp://example.com/file").is_err());
        assert!(policy.validate_url("http://example.com:22/file").is_err());
    }

    #[test]
    fn test_ssrf_policy_allow_private_ips() {
        let policy = SsrfPolicy::default().with_allow_private_ips(true);
        assert!(policy.validate_url("http://127.0.0.1/secret").is_ok());
        assert!(policy.validate_url("http://192.168.1.1/admin").is_ok());
    }

    #[test]
    fn test_cidr_matching() {
        let policy = SsrfPolicy::default().with_blocked_cidr("93.184.0.0/16");
        assert!(policy.validate_url("http://93.184.216.34/file").is_err());
    }
}
