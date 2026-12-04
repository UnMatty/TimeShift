//! HTTP-клиент Local REST API плагина Obsidian.
//!
//! Операции, которые нужны TimeShift: `read_note` (GET — свежее чтение перед
//! любой записью), `write_note` (PUT — полная перезапись прочитанного текста)
//! и `search` (встроенный поиск Obsidian — для поля «связь» формы добавления).

use std::time::Duration;

use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("некорректный адрес заметки: {0}")]
    BadUrl(String),
    #[error("хранилище недоступно: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("хранилище вернуло статус {0}")]
    Status(StatusCode),
    #[error("заметки нет в хранилище: {0}")]
    NotFound(String),
}

pub struct VaultClient {
    http: Client,
    base: Url,
    api_key: String,
}

impl VaultClient {
    /// Сборка клиента из конфига. `danger_accept_invalid_certs` включается только
    /// для loopback-хостов (самоподписанный сертификат плагина; ARCHITECTURE, «Клиент Local REST API»).
    pub fn new(api_url: &str, api_key: &str) -> Result<Self, String> {
        let mut base = Url::parse(api_url).map_err(|e| format!("некорректный api_url: {e}"))?;
        if !matches!(base.scheme(), "https" | "http") {
            return Err("api_url должен начинаться с http(s)://".into());
        }
        let host = base
            .host_str()
            .ok_or("в api_url нет хоста")?
            .to_ascii_lowercase();
        let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1");
        let path = base.path().to_string();
        if !path.ends_with('/') {
            base.set_path(&format!("{path}/"));
        }

        let mut builder = Client::builder().timeout(Duration::from_secs(15));
        if loopback {
            builder = builder.danger_accept_invalid_certs(true);
        }
        let http = builder.build().map_err(|e| format!("HTTP-клиент: {e}"))?;
        Ok(Self {
            http,
            base,
            api_key: api_key.to_string(),
        })
    }

    /// URL заметки: `{base}vault/{путь}` с percent-кодированием по сегментам —
    /// пути заметок содержат эмодзи, пробелы и кириллицу («☀️ Сегодня.md»),
    /// а разделитель `/` кодировать нельзя.
    pub fn note_url(&self, path: &str) -> Result<Url, VaultError> {
        let trimmed = path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return Err(VaultError::BadUrl(path.into()));
        }
        let encoded = trimmed
            .split('/')
            .map(urlencoding::encode)
            .collect::<Vec<_>>()
            .join("/");
        self.base
            .join(&format!("vault/{encoded}"))
            .map_err(|e| VaultError::BadUrl(e.to_string()))
    }

    fn request(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        self.http
            .request(method, url)
            .header("Authorization", format!("Bearer {}", self.api_key))
    }

    /// Свежее чтение заметки (правило «перезапись только после чтения»).
    pub async fn read_note(&self, path: &str) -> Result<String, VaultError> {
        let response = self
            .request(reqwest::Method::GET, self.note_url(path)?)
            .send()
            .await?;
        match response.status() {
            StatusCode::NOT_FOUND => Err(VaultError::NotFound(path.into())),
            status if !status.is_success() => Err(VaultError::Status(status)),
            _ => Ok(response.text().await?),
        }
    }

    /// Полная перезапись заметки (создаёт файл, если его ещё нет).
    pub async fn write_note(&self, path: &str, content: &str) -> Result<(), VaultError> {
        let response = self
            .request(reqwest::Method::PUT, self.note_url(path)?)
            .header("Content-Type", "text/plain")
            .body(content.to_string())
            .send()
            .await?;
        match response.status() {
            status if status.is_success() => Ok(()),
            status => Err(VaultError::Status(status)),
        }
    }

    /// URL поиска: `search/simple/?query=…&contextLength=0&maxResults=N`.
    fn search_url(&self, query: &str, limit: u32) -> Result<Url, VaultError> {
        self.base
            .join(&format!(
                "search/simple/?query={}&contextLength=0&maxResults={limit}",
                urlencoding::encode(query)
            ))
            .map_err(|e| VaultError::BadUrl(e.to_string()))
    }

    /// Встроенный поиск Obsidian; пути заметок — в порядке релевантности,
    /// ранжирование под связь — `rank_notes`.
    ///
    /// Свежие версии плагина принимают только `POST /search/simple/`, старые —
    /// `GET`: при 404/405 на POST повторяем запросом GET. Из ответа читается
    /// одно поле `filename`: остальной формат (score, matches) между версиями
    /// плагина менялся.
    pub async fn search(&self, query: &str, limit: u32) -> Result<Vec<String>, VaultError> {
        let url = self.search_url(query, limit)?;
        let mut response = self
            .request(reqwest::Method::POST, url.clone())
            .send()
            .await?;
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
        ) {
            response = self.request(reqwest::Method::GET, url).send().await?;
        }
        let status = response.status();
        if !status.is_success() {
            return Err(VaultError::Status(status));
        }
        let entries: Vec<SearchEntry> = response.json().await?;
        Ok(entries.into_iter().filter_map(|e| e.filename).collect())
    }
}

/// Одна строка ответа `/search/simple/`: надёжно есть только `filename`.
#[derive(Deserialize)]
struct SearchEntry {
    #[serde(default)]
    filename: Option<String>,
}

/// Заметка-кандидат на поле «связь».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SearchHit {
    /// Путь заметки в хранилище, как его вернул поиск (с `.md`).
    pub path: String,
    /// Имя заметки без расширения — то, что показываем и что идёт в `[[связь]]`.
    pub title: String,
    /// Имя заметки содержит все слова запроса.
    pub name_match: bool,
}

/// Варианты для связи из результатов поиска: только заметки, первыми — те, у
/// кем слова запроса есть в имени (в порядке релевантности Obsidian), дальше
/// остальные — поиск полнотекстовый и без этого тонет в содержаниях заметок.
pub fn rank_notes(files: Vec<String>, query: &str) -> Vec<SearchHit> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|t| !t.is_empty())
        .collect();
    let mut hits: Vec<SearchHit> = files
        .into_iter()
        .filter(|f| f.ends_with(".md"))
        .filter_map(|path| {
            let trimmed = path.trim_end_matches(".md");
            let title = trimmed.rsplit('/').next().unwrap_or(trimmed).trim();
            if title.is_empty() {
                return None;
            }
            let title = title.to_string();
            let lower = title.to_lowercase();
            Some(SearchHit {
                name_match: tokens.iter().all(|t| lower.contains(t.as_str())),
                path,
                title,
            })
        })
        .collect();
    // Стабильная сортировка: внутри групп — порядок, который дал Obsidian.
    hits.sort_by_key(|h| !h.name_match);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(url: &str) -> VaultClient {
        VaultClient::new(url, "test-key").expect("клиент")
    }

    #[test]
    fn note_url_encodes_emoji_and_cyrillic() {
        let c = client("https://127.0.0.1:27124");
        let url = c.note_url("☀️ Сегодня.md").expect("url");
        assert_eq!(
            url.as_str(),
            "https://127.0.0.1:27124/vault/%E2%98%80%EF%B8%8F%20%D0%A1%D0%B5%D0%B3%D0%BE%D0%B4%D0%BD%D1%8F.md"
        );
    }

    #[test]
    fn nested_paths_are_preserved() {
        let c = client("https://127.0.0.1:27124/");
        let url = c.note_url("⏱ Фокус-логи/2026-10-28.md").expect("url");
        assert!(
            url.path().starts_with("/vault/") && url.path().ends_with("/2026-10-28.md"),
            "разделитель пути не должен кодироваться: {}",
            url.path()
        );
        assert_eq!(url.host_str(), Some("127.0.0.1"));
    }

    #[test]
    fn base_without_trailing_slash_still_works() {
        let c = client("https://127.0.0.1:27124");
        let url = c.note_url("x.md").expect("url");
        assert_eq!(url.path(), "/vault/x.md");
    }

    #[test]
    fn empty_path_is_rejected() {
        let c = client("https://127.0.0.1:27124");
        assert!(matches!(c.note_url("   "), Err(VaultError::BadUrl(_))));
        assert!(matches!(c.note_url("/"), Err(VaultError::BadUrl(_))));
    }

    #[test]
    fn invalid_urls_are_rejected() {
        assert!(VaultClient::new("ftp://127.0.0.1", "k").is_err());
        assert!(VaultClient::new("не url", "k").is_err());
    }

    #[test]
    fn search_url_encodes_query_and_limits_results() {
        let c = client("https://127.0.0.1:27124");
        let url = c.search_url("Дом и быт", 20).expect("url");
        assert_eq!(url.path(), "/search/simple/");
        assert!(
            url.query()
                .unwrap()
                .starts_with("query=%D0%94%D0%BE%D0%BC%20%D0%B8%20%D0%B1%D1%8B%D1%82&")
        );
        assert!(
            url.query()
                .unwrap()
                .ends_with("&contextLength=0&maxResults=20")
        );
    }

    #[test]
    fn rank_notes_puts_name_matches_first_and_skips_non_notes() {
        // Порядок Obsidian: содержательные совпадения впереди, нужная заметка третьей.
        let files = vec![
            "Заметки/Архив/2026-10.md".into(),
            "06 Знания/Радар/2026-10-09 радар.md".into(),
            "Заметки/Области/Дом и быт.md".into(),
            "Заметки/Области/Дом и быт.pdf".into(),
            "папка/.md".into(),
        ];
        let hits = rank_notes(files, "дом и БЫТ");
        assert_eq!(
            hits.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(),
            vec!["Дом и быт", "2026-10", "2026-10-09 радар"],
            "совпадение по имени — первым, не-заметки и безымянные — мимо"
        );
        assert_eq!(hits[0].path, "Заметки/Области/Дом и быт.md");
        assert!(hits[0].name_match && !hits[1].name_match);
        // Пустой запрос: имя всегда «совпадает», порядок Obsidian сохраняется.
        let plain = rank_notes(vec!["a/x.md".into(), "b/y.md".into()], "  ");
        assert_eq!(
            plain.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(),
            vec!["x", "y"]
        );
        assert!(plain.iter().all(|h| h.name_match));
    }
}
