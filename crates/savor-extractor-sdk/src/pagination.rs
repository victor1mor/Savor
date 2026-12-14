use serde::{Deserialize, Serialize};

/// Cursor opaco usado pelos extractors para paginação, podendo ser persistido e retomado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCursor {
    /// O estado interno opaco, que o extractor sabe como interpretar.
    /// Ex: Uma string JSON encodada em base64, ou o ID do último item, ou page_token do provedor.
    state: String,
}

impl PageCursor {
    /// Cria um novo cursor com o estado passado.
    pub fn new(state: impl Into<String>) -> Self {
        Self {
            state: state.into(),
        }
    }

    /// Retorna o estado opaco.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// Converte um struct serializável em cursor JSON
    pub fn from_json<T: Serialize>(value: &T) -> Result<Self, serde_json::Error> {
        let json = serde_json::to_string(value)?;
        Ok(Self::new(json))
    }

    /// Decodifica o cursor JSON para um struct
    pub fn to_json<T: for<'de> Deserialize<'de>>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_str(&self.state)
    }
}
