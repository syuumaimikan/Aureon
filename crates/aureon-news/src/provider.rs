//! News provider abstraction and implementations

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub id: String,
    pub title: String,
    pub content: String,
    pub source: String,
    pub published_at: DateTime<Utc>,
    pub url: String,
}

#[async_trait::async_trait]
pub trait NewsProvider: Send + Sync {
    /// Fetch recent news items
    async fn fetch_news(&self, limit: usize) -> Result<Vec<NewsItem>, Box<dyn std::error::Error>>;

    /// Search for news by keyword
    async fn search_news(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<NewsItem>, Box<dyn std::error::Error>>;

    /// Get provider name
    fn provider_name(&self) -> &'static str;
}

/// Mock news provider for testing
pub struct MockNewsProvider;

#[async_trait::async_trait]
impl NewsProvider for MockNewsProvider {
    async fn fetch_news(&self, _limit: usize) -> Result<Vec<NewsItem>, Box<dyn std::error::Error>> {
        Ok(vec![
            NewsItem {
                id: "mock-1".to_string(),
                title: "Fed Announces Rate Hike".to_string(),
                content: "The Federal Reserve raised interest rates by 25 basis points in response to inflation concerns.".to_string(),
                source: "Reuters".to_string(),
                published_at: Utc::now(),
                url: "https://example.com/news/1".to_string(),
            },
            NewsItem {
                id: "mock-2".to_string(),
                title: "Tech Stock Earnings Beat".to_string(),
                content: "Major tech company reports Q3 earnings that exceed analyst expectations.".to_string(),
                source: "Bloomberg".to_string(),
                published_at: Utc::now(),
                url: "https://example.com/news/2".to_string(),
            },
        ])
    }

    async fn search_news(
        &self,
        query: &str,
        _limit: usize,
    ) -> Result<Vec<NewsItem>, Box<dyn std::error::Error>> {
        Ok(vec![NewsItem {
            id: format!("mock-search-{}", query),
            title: format!("News about {}", query),
            content: format!("This is mock news content about {}", query),
            source: "Mock Source".to_string(),
            published_at: Utc::now(),
            url: format!("https://example.com/news/{}", query),
        }])
    }

    fn provider_name(&self) -> &'static str {
        "mock"
    }
}
