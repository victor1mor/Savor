//! Identificadores fortemente tipados do domínio Savor.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

use crate::errors::{ErrorCategory, SavorError, SavorResult};

macro_rules! define_id_type {
    ($name:ident, $doc:expr, $prefix:expr) => {
        #[doc = $doc]
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Cria um novo identificador aleatório (UUID v4).
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Cria a partir de um `Uuid` pré-existente.
            pub const fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            /// Retorna a referência ao `Uuid` interno.
            pub const fn as_uuid(&self) -> &Uuid {
                &self.0
            }

            /// Tenta realizar o parse de uma string contendo um UUID válido.
            pub fn parse(input: &str) -> SavorResult<Self> {
                input.parse()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = SavorError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self).map_err(|err| {
                    SavorError::new(
                        "INVALID_ID",
                        ErrorCategory::Input,
                        format!(
                            "Identificador {} inválido ('{}'): {}",
                            stringify!($name),
                            s,
                            err
                        ),
                    )
                })
            }
        }

        impl From<Uuid> for $name {
            fn from(uuid: Uuid) -> Self {
                Self(uuid)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl TryFrom<&str> for $name {
            type Error = SavorError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                value.parse()
            }
        }

        impl TryFrom<String> for $name {
            type Error = SavorError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }
    };
}

define_id_type!(
    JobId,
    "Identificador único de um Job de agendamento/execução.",
    "job"
);
define_id_type!(PlanId, "Identificador único de um DownloadPlan.", "plan");
define_id_type!(
    ArtifactId,
    "Identificador único de um Artefato de mídia ou arquivo.",
    "art"
);
define_id_type!(
    RequestId,
    "Identificador único de um DownloadRequest.",
    "req"
);
define_id_type!(
    EventId,
    "Identificador único de um Evento de domínio Savor.",
    "evt"
);
define_id_type!(
    WorkerId,
    "Identificador único de um Worker do scheduler.",
    "wrk"
);
