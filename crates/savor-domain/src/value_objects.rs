//! Value objects do domínio Savor (ByteCount, Bitrate, Resolution, FrameRate).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Quantidade de bytes com métodos auxiliares e exibição legível.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ByteCount(u64);

impl ByteCount {
    /// Cria uma nova instância a partir da quantidade de bytes.
    pub const fn from_bytes(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Retorna a quantidade de bytes como `u64`.
    pub const fn as_u64(&self) -> u64 {
        self.0
    }

    /// Formata como string legível (ex: "1.50 MB", "500 B", "12.30 GB").
    pub fn to_human_readable(&self) -> String {
        const KB: u64 = 1024;
        const MB: u64 = KB * 1024;
        const GB: u64 = MB * 1024;
        const TB: u64 = GB * 1024;

        let b = self.0;
        if b >= TB {
            format!("{:.2} TB", b as f64 / TB as f64)
        } else if b >= GB {
            format!("{:.2} GB", b as f64 / GB as f64)
        } else if b >= MB {
            format!("{:.2} MB", b as f64 / MB as f64)
        } else if b >= KB {
            format!("{:.2} KB", b as f64 / KB as f64)
        } else {
            format!("{b} B")
        }
    }
}

impl fmt::Display for ByteCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<u64> for ByteCount {
    fn from(bytes: u64) -> Self {
        Self(bytes)
    }
}

impl From<ByteCount> for u64 {
    fn from(bc: ByteCount) -> Self {
        bc.0
    }
}

/// Bitrate em bits por segundo (bps).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bitrate(u64);

impl Bitrate {
    /// Cria uma instância a partir de bits por segundo.
    pub const fn from_bps(bps: u64) -> Self {
        Self(bps)
    }

    /// Cria uma instância a partir de kilobits por segundo (kbps).
    pub const fn from_kbps(kbps: u64) -> Self {
        Self(kbps * 1000)
    }

    /// Retorna o valor em bits por segundo.
    pub const fn as_bps(&self) -> u64 {
        self.0
    }

    /// Retorna o valor aproximado em kbps.
    pub const fn as_kbps(&self) -> u64 {
        self.0 / 1000
    }

    /// Formata como string legível (ex: "128 kbps", "5.20 Mbps").
    pub fn to_human_readable(&self) -> String {
        let bps = self.0;
        if bps >= 1_000_000 {
            format!("{:.2} Mbps", bps as f64 / 1_000_000.0)
        } else if bps >= 1_000 {
            format!("{} kbps", bps / 1_000)
        } else {
            format!("{bps} bps")
        }
    }
}

impl fmt::Display for Bitrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<u64> for Bitrate {
    fn from(bps: u64) -> Self {
        Self(bps)
    }
}

impl From<Bitrate> for u64 {
    fn from(b: Bitrate) -> Self {
        b.0
    }
}

/// Resolução visual (largura e altura em pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Resolution {
    /// Largura em pixels.
    pub width: u32,
    /// Altura em pixels.
    pub height: u32,
}

impl Resolution {
    /// Cria uma nova resolução.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Retorna o total de pixels (largura * altura).
    pub const fn total_pixels(&self) -> u64 {
        (self.width as u64) * (self.height as u64)
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Taxa de quadros por segundo (FPS).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FrameRate(f32);

impl FrameRate {
    /// Cria uma instância a partir de fps como f32.
    pub const fn new(fps: f32) -> Self {
        Self(fps)
    }

    /// Retorna o valor em fps.
    pub const fn as_f32(&self) -> f32 {
        self.0
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2} fps", self.0)
    }
}

impl From<f32> for FrameRate {
    fn from(fps: f32) -> Self {
        Self(fps)
    }
}
