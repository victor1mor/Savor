//! AST e parser determinístico para a DSL de seleção de formatos.
//!
//! Não utiliza eval, prevenindo execução de código arbitrário.

use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operator {
    Eq,         // =
    NotEq,      // !=
    StartsWith, // ^=
    EndsWith,   // $=
    Contains,   // *=
    Gt,         // >
    Lt,         // <
    GtEq,       // >=
    LtEq,       // <=
}

impl Operator {
    fn from_str_prefix(s: &str) -> Option<(Self, usize)> {
        if s.starts_with("!=") {
            Some((Operator::NotEq, 2))
        } else if s.starts_with("^=") {
            Some((Operator::StartsWith, 2))
        } else if s.starts_with("$=") {
            Some((Operator::EndsWith, 2))
        } else if s.starts_with("*=") {
            Some((Operator::Contains, 2))
        } else if s.starts_with(">=") {
            Some((Operator::GtEq, 2))
        } else if s.starts_with("<=") {
            Some((Operator::LtEq, 2))
        } else if s.starts_with('>') {
            Some((Operator::Gt, 1))
        } else if s.starts_with('<') {
            Some((Operator::Lt, 1))
        } else if s.starts_with('=') {
            Some((Operator::Eq, 1))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub field: String,
    pub operator: Operator,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatQuery {
    Best,
    BestVideo,
    BestAudio,
    BestImage,
    FormatId(String),
}

impl FromStr for FormatQuery {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "best" => Ok(FormatQuery::Best),
            "bestvideo" => Ok(FormatQuery::BestVideo),
            "bestaudio" => Ok(FormatQuery::BestAudio),
            "bestimage" => Ok(FormatQuery::BestImage),
            _ => Ok(FormatQuery::FormatId(s.to_string())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    pub query: FormatQuery,
    pub filters: Vec<Filter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompoundSelector {
    pub selectors: Vec<Selector>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub position: usize,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Parse erro na posição {}: {}",
            self.position, self.message
        )
    }
}

impl std::error::Error for ParseError {}

pub fn parse_format_dsl(input: &str) -> Result<CompoundSelector, ParseError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ParseError {
            message: "DSL vazia".to_string(),
            position: 0,
        });
    }

    let mut selectors = Vec::new();
    let mut current_pos = 0;

    let parts = input.split('+');
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            return Err(ParseError {
                message: "Seletor vazio encontrado".to_string(),
                position: current_pos,
            });
        }

        selectors.push(parse_selector(part, current_pos)?);
        current_pos += part.len() + 1; // +1 for the '+'
    }

    Ok(CompoundSelector { selectors })
}

fn parse_selector(part: &str, global_offset: usize) -> Result<Selector, ParseError> {
    // Find the first '[' if any
    let bracket_idx = part.find('[');

    let query_str = match bracket_idx {
        Some(idx) => &part[..idx],
        None => part,
    };

    let query = FormatQuery::from_str(query_str).map_err(|_| ParseError {
        message: format!("Token de formato inválido: {query_str}"),
        position: global_offset,
    })?;
    let mut filters = Vec::new();

    if let Some(mut start_idx) = bracket_idx {
        let mut filter_str = &part[start_idx..];

        while !filter_str.is_empty() {
            if !filter_str.starts_with('[') {
                return Err(ParseError {
                    message: "Esperava '[' para iniciar filtro".to_string(),
                    position: global_offset + start_idx,
                });
            }

            let end_idx = filter_str.find(']').ok_or_else(|| ParseError {
                message: "Filtro não fechado com ']'".to_string(),
                position: global_offset + start_idx,
            })?;

            let content = &filter_str[1..end_idx];
            let filter = parse_filter(content, global_offset + start_idx + 1)?;
            filters.push(filter);

            start_idx += end_idx + 1;
            filter_str = &part[start_idx..];
        }
    }

    Ok(Selector { query, filters })
}

fn parse_filter(content: &str, offset: usize) -> Result<Filter, ParseError> {
    let mut op_start = None;
    let mut op_len = 0;
    let mut operator = None;

    // Search for operators
    for (i, _) in content.char_indices() {
        let rem = &content[i..];
        if let Some((op, len)) = Operator::from_str_prefix(rem) {
            op_start = Some(i);
            op_len = len;
            operator = Some(op);
            break;
        }
    }

    if let (Some(start), Some(op)) = (op_start, operator) {
        let field = content[..start].trim().to_string();
        let value = content[start + op_len..].trim().to_string();

        if field.is_empty() {
            return Err(ParseError {
                message: "Nome do campo no filtro vazio".to_string(),
                position: offset,
            });
        }

        Ok(Filter {
            field,
            operator: op,
            value,
        })
    } else {
        Err(ParseError {
            message: "Operador inválido ou faltando no filtro".to_string(),
            position: offset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple() {
        let ast = parse_format_dsl("best").unwrap();
        assert_eq!(ast.selectors.len(), 1);
        assert_eq!(ast.selectors[0].query, FormatQuery::Best);
        assert!(ast.selectors[0].filters.is_empty());
    }

    #[test]
    fn test_parse_with_filter() {
        let ast = parse_format_dsl("best[height<=1080]").unwrap();
        assert_eq!(ast.selectors.len(), 1);
        assert_eq!(ast.selectors[0].query, FormatQuery::Best);
        assert_eq!(ast.selectors[0].filters.len(), 1);
        assert_eq!(ast.selectors[0].filters[0].field, "height");
        assert_eq!(ast.selectors[0].filters[0].operator, Operator::LtEq);
        assert_eq!(ast.selectors[0].filters[0].value, "1080");
    }

    #[test]
    fn test_parse_compound() {
        let ast = parse_format_dsl("bestvideo[codec^=av1]+bestaudio").unwrap();
        assert_eq!(ast.selectors.len(), 2);
        assert_eq!(ast.selectors[0].query, FormatQuery::BestVideo);
        assert_eq!(ast.selectors[0].filters[0].field, "codec");
        assert_eq!(ast.selectors[0].filters[0].operator, Operator::StartsWith);
        assert_eq!(ast.selectors[0].filters[0].value, "av1");

        assert_eq!(ast.selectors[1].query, FormatQuery::BestAudio);
        assert!(ast.selectors[1].filters.is_empty());
    }

    #[test]
    fn test_parse_errors() {
        assert!(parse_format_dsl("best[height<=1080").is_err());
        assert!(parse_format_dsl("best[<=1080]").is_err());
        assert!(parse_format_dsl("best[height?]").is_err());
    }
}
