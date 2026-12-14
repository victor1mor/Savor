use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TemplateError {
    #[error("Variável de metadados não encontrada no contexto de resolução: {0}")]
    MissingVariable(String),
    #[error("Sintaxe de template inválida: {0}")]
    InvalidSyntax(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    Literal(String),
    Variable(String),
}

/// Representa a AST (Abstract Syntax Tree) de um template de nome de arquivo ou caminho.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    parts: Vec<TemplatePart>,
}

impl Template {
    /// Faz o parse de uma string de template, retornando a AST.
    pub fn parse(input: &str) -> Result<Self, TemplateError> {
        let mut parts = Vec::new();
        let mut chars = input.chars().peekable();
        let mut current_literal = String::new();

        while let Some(c) = chars.next() {
            if c == '{' {
                if !current_literal.is_empty() {
                    parts.push(TemplatePart::Literal(current_literal.clone()));
                    current_literal.clear();
                }

                let mut var_name = String::new();
                let mut closed = false;
                for vc in chars.by_ref() {
                    if vc == '}' {
                        closed = true;
                        break;
                    }
                    var_name.push(vc);
                }

                if !closed {
                    return Err(TemplateError::InvalidSyntax(
                        "Chave '{' não fechada".to_string(),
                    ));
                }

                let var_name = var_name.trim().to_string();
                if var_name.is_empty() {
                    return Err(TemplateError::InvalidSyntax(
                        "Variável vazia '{}' não é permitida".to_string(),
                    ));
                }
                parts.push(TemplatePart::Variable(var_name));
            } else {
                current_literal.push(c);
            }
        }

        if !current_literal.is_empty() {
            parts.push(TemplatePart::Literal(current_literal));
        }

        Ok(Self { parts })
    }

    /// Resolve (renderiza) o template substituindo as variáveis fornecidas.
    pub fn render(&self, vars: &HashMap<String, String>) -> Result<String, TemplateError> {
        let mut result = String::new();
        for part in &self.parts {
            match part {
                TemplatePart::Literal(lit) => result.push_str(lit),
                TemplatePart::Variable(var) => {
                    let val = vars
                        .get(var)
                        .ok_or_else(|| TemplateError::MissingVariable(var.clone()))?;
                    result.push_str(val);
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_and_render() {
        let t = Template::parse("Downloads/{platform}/{creator}/{title}.{ext}").unwrap();
        let mut vars = HashMap::new();
        vars.insert("platform".to_string(), "yt".to_string());
        vars.insert("creator".to_string(), "channel".to_string());
        vars.insert("title".to_string(), "video".to_string());
        vars.insert("ext".to_string(), "mp4".to_string());

        assert_eq!(t.render(&vars).unwrap(), "Downloads/yt/channel/video.mp4");
    }

    #[test]
    fn test_missing_variable() {
        let t = Template::parse("{title}_{date}").unwrap();
        let mut vars = HashMap::new();
        vars.insert("title".to_string(), "video".to_string());

        assert!(matches!(t.render(&vars), Err(TemplateError::MissingVariable(v)) if v == "date"));
    }

    #[test]
    fn test_invalid_syntax() {
        assert!(matches!(
            Template::parse("a {b c"),
            Err(TemplateError::InvalidSyntax(_))
        ));
        assert!(matches!(
            Template::parse("a {} c"),
            Err(TemplateError::InvalidSyntax(_))
        ));
    }
}
