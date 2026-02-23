use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde::{Deserialize, Serialize};

// ── Output schema (matches competition spec) ────────────────────────────────

#[derive(Serialize)]
struct Submission {
    median_price_usd: f64,
    sources: Vec<PricePoint>,
    calculation_method: &'static str,
    calculated_at: String,
    code_or_logs: String,
}

#[derive(Clone, Serialize)]
struct PricePoint {
    api: &'static str,
    price: f64,
    timestamp: String,
}

// ── Per-exchange response shapes ─────────────────────────────────────────────

#[derive(Deserialize)]
struct CoinGecko {
    near: CoinGeckoInner,
}
#[derive(Deserialize)]
struct CoinGeckoInner {
    usd: f64,
}

#[derive(Deserialize)]
struct Binance {
    price: String,
}

#[derive(Deserialize)]
struct CoinbaseOuter {
    data: CoinbaseData,
}
#[derive(Deserialize)]
struct CoinbaseData {
    amount: String,
}

#[derive(Deserialize)]
struct KrakenOuter {
    result: std::collections::HashMap<String, KrakenTicker>,
}
#[derive(Deserialize)]
struct KrakenTicker {
    /// Last trade: [price, lot-volume]
    c: Vec<String>,
}

#[derive(Deserialize)]
struct KuCoinOuter {
    data: KuCoinData,
}
#[derive(Deserialize)]
struct KuCoinData {
    price: String,
}

// ── Fetchers (one per exchange) ──────────────────────────────────────────────

async fn fetch_coingecko(client: &Client) -> Result<PricePoint, String> {
    let url = "https://api.coingecko.com/api/v3/simple/price?ids=near&vs_currencies=usd";
    let resp: CoinGecko = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("coingecko request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("coingecko parse failed: {e}"))?;

    Ok(PricePoint {
        api: "coingecko",
        price: resp.near.usd,
        timestamp: Utc::now().to_rfc3339(),
    })
}

async fn fetch_binance(client: &Client) -> Result<PricePoint, String> {
    let url = "https://api.binance.com/api/v3/ticker/price?symbol=NEARUSDT";
    let resp: Binance = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("binance request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("binance parse failed: {e}"))?;

    let price: f64 = resp
        .price
        .parse()
        .map_err(|e| format!("binance price parse: {e}"))?;

    Ok(PricePoint {
        api: "binance",
        price,
        timestamp: Utc::now().to_rfc3339(),
    })
}

async fn fetch_coinbase(client: &Client) -> Result<PricePoint, String> {
    let url = "https://api.coinbase.com/v2/prices/NEAR-USD/spot";
    let resp: CoinbaseOuter = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("coinbase request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("coinbase parse failed: {e}"))?;

    let price: f64 = resp
        .data
        .amount
        .parse()
        .map_err(|e| format!("coinbase price parse: {e}"))?;

    Ok(PricePoint {
        api: "coinbase",
        price,
        timestamp: Utc::now().to_rfc3339(),
    })
}

async fn fetch_kraken(client: &Client) -> Result<PricePoint, String> {
    let url = "https://api.kraken.com/0/public/Ticker?pair=NEARUSD";
    let resp: KrakenOuter = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("kraken request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("kraken parse failed: {e}"))?;

    let ticker = resp
        .result
        .values()
        .next()
        .ok_or("kraken: empty result")?;

    let price: f64 = ticker
        .c
        .first()
        .ok_or("kraken: missing last-trade price")?
        .parse()
        .map_err(|e| format!("kraken price parse: {e}"))?;

    Ok(PricePoint {
        api: "kraken",
        price,
        timestamp: Utc::now().to_rfc3339(),
    })
}

async fn fetch_kucoin(client: &Client) -> Result<PricePoint, String> {
    let url = "https://api.kucoin.com/api/v1/market/orderbook/level1?symbol=NEAR-USDT";
    let resp: KuCoinOuter = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("kucoin request failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("kucoin parse failed: {e}"))?;

    let price: f64 = resp
        .data
        .price
        .parse()
        .map_err(|e| format!("kucoin price parse: {e}"))?;

    Ok(PricePoint {
        api: "kucoin",
        price,
        timestamp: Utc::now().to_rfc3339(),
    })
}

// ── Core logic ───────────────────────────────────────────────────────────────

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

#[tokio::main]
async fn main() {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("failed to build HTTP client");

    // Fire all requests concurrently.
    let results = tokio::join!(
        fetch_coingecko(&client),
        fetch_binance(&client),
        fetch_coinbase(&client),
        fetch_kraken(&client),
        fetch_kucoin(&client),
    );

    let mut sources: Vec<PricePoint> = Vec::new();
    let mut logs: Vec<String> = Vec::new();

    // Collect successes, log failures.
    for result in [results.0, results.1, results.2, results.3, results.4] {
        match result {
            Ok(point) => {
                logs.push(format!("[OK]   {:<10} ${:.4}", point.api, point.price));
                sources.push(point);
            }
            Err(err) => {
                logs.push(format!("[FAIL] {err}"));
            }
        }
    }

    eprintln!("── Fetch Results ──");
    for line in &logs {
        eprintln!("  {line}");
    }

    if sources.len() < 2 {
        eprintln!("ERROR: fewer than 2 sources succeeded — cannot compute reliable median");
        std::process::exit(1);
    }

    let mut prices: Vec<f64> = sources.iter().map(|s| s.price).collect();
    let median_price = median(&mut prices);

    eprintln!("── Median ──");
    eprintln!("  ${median_price:.4} (from {} sources)", sources.len());

    let submission = Submission {
        median_price_usd: median_price,
        sources,
        calculation_method: "median",
        calculated_at: Utc::now().to_rfc3339(),
        code_or_logs: format!(
            "https://github.com/Evrard-Nil/near-oracle\n\n{}",
            logs.join("\n")
        ),
    };

    println!("{}", serde_json::to_string_pretty(&submission).unwrap());
}
