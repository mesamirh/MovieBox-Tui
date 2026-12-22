use std::io::{self, Write};

use moviebox_tui::providers::models::{CatalogItem, ProviderKind};
use moviebox_tui::service::MovieBoxService;

const USAGE: &str = "Usage: moviebox-tui search <query> [--provider <name>] [--json]";

struct SearchOptions<'a> {
    query: &'a str,
    provider: Option<ProviderKind>,
}

fn parse_args(args: &[String]) -> Result<SearchOptions<'_>, String> {
    let mut query = None;
    let mut provider = None;
    let mut positional_only = false;
    let mut args = args.iter().map(String::as_str);

    while let Some(arg) = args.next() {
        if !positional_only {
            match arg {
                "--" => {
                    positional_only = true;
                    continue;
                }
                "--json" => continue,
                "--provider" => {
                    if provider.is_some() {
                        return Err("--provider may only be specified once".into());
                    }
                    let name = args
                        .next()
                        .filter(|value| !value.starts_with('-'))
                        .ok_or("--provider requires a name")?;
                    provider = Some(
                        ProviderKind::parse(name)
                            .ok_or_else(|| format!("unknown provider: {name}"))?,
                    );
                    continue;
                }
                option if option.starts_with('-') => {
                    return Err(format!("unknown option: {option}"));
                }
                _ => {}
            }
        }

        if query.replace(arg.trim()).is_some() {
            return Err("search accepts one query; quote queries containing spaces".into());
        }
    }

    let query = query
        .filter(|query| !query.is_empty())
        .ok_or("search requires a non-empty query")?;
    Ok(SearchOptions { query, provider })
}

pub async fn run(args: &[String]) -> io::Result<i32> {
    if matches!(args, [arg] if matches!(arg.as_str(), "-h" | "--help")) {
        let providers = ProviderKind::ENABLED
            .into_iter()
            .chain([ProviderKind::Addons])
            .map(ProviderKind::cache_key)
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "{USAGE}\n\n\
             Search the first page without opening the TUI.\n\
             --provider  Override the provider saved in settings ({providers}).\n\
             --json      Write results as a JSON array to stdout and errors as JSON to stderr.\n\n\
             Exit codes: 0 success (including no results), 1 search failure, 2 invalid arguments."
        );
        return Ok(0);
    }

    let json = args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(message) => {
            write_error(json, "invalid_arguments", &message)?;
            if !json {
                writeln!(io::stderr(), "{USAGE}")?;
            }
            return Ok(2);
        }
    };
    let provider = options
        .provider
        .unwrap_or_else(|| moviebox_tui::config::load().active_provider);
    let result = MovieBoxService::new()
        .search_typed(provider, options.query, 1)
        .await;

    match result {
        Ok(items) => {
            write_results(&mut io::stdout().lock(), &items, json)?;
            Ok(0)
        }
        Err(error) => {
            write_error(json, "search_failed", &error.user_message(provider))?;
            Ok(1)
        }
    }
}

fn write_results(out: &mut impl Write, items: &[CatalogItem], json: bool) -> io::Result<()> {
    if json {
        serde_json::to_writer(&mut *out, items)?;
        return writeln!(out);
    }
    if items.is_empty() {
        return writeln!(out, "No results found.");
    }

    for item in items {
        let title = item.title.replace(char::is_control, " ");
        let id = item.id.value.replace(char::is_control, " ");
        writeln!(out, "{title}\t{}:{id}", item.id.provider.cache_key())?;
    }
    Ok(())
}

fn write_error(json: bool, code: &str, message: &str) -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    if json {
        let error = serde_json::json!({ "error": { "code": code, "message": message } });
        writeln!(stderr, "{error}")
    } else {
        writeln!(stderr, "error: {message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moviebox_tui::providers::models::{MediaType, ProviderMediaId};

    #[test]
    fn writes_search_results_in_both_formats() {
        let item = CatalogItem {
            id: ProviderMediaId {
                provider: ProviderKind::MovieBox,
                value: "123".into(),
            },
            title: "Example Movie".into(),
            media_type: MediaType::Movie,
            year: None,
            poster_url: None,
            season_count: None,
        };
        let items = [item];
        let mut output = Vec::new();

        write_results(&mut output, &items, false).unwrap();
        assert_eq!(output, b"Example Movie\tmoviebox:123\n");

        output.clear();
        write_results(&mut output, &items, true).unwrap();
        let parsed: Vec<CatalogItem> = serde_json::from_slice(&output).unwrap();
        assert_eq!(parsed, items);

        output.clear();
        write_results(&mut output, &[], true).unwrap();
        assert_eq!(output, b"[]\n");
    }
}
