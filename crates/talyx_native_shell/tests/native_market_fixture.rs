//! Test-only least-privilege native transport lab. No app/production route,
//! generic Market client, desktop token, Origin forgery, reducer or renderer.
use serde_json::Value;
use std::time::Duration;
use url::Url;

struct FixtureRead {
    url: Url,
    agent: ureq::Agent,
}

impl FixtureRead {
    fn new(value: &str) -> Self {
        let url = Url::parse(value).unwrap();
        assert_eq!(url.scheme(), "http");
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert!(url.port().is_some());
        assert_eq!(url.path(), "/__fixture__/native-market-history");
        assert!(url.username().is_empty() && url.password().is_none());
        assert!(url.query().is_none() && url.fragment().is_none());
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(18)))
            .build()
            .into();
        Self { url, agent }
    }
    fn request(&self, token: &str, input: &Value, wrong_origin: bool) -> (u16, Value) {
        let mut request = self
            .agent
            .post(self.url.as_str())
            .header("Authorization", &format!("Bearer {token}"));
        // Only a negative fixture case sends an Origin; the native read
        // transport always omits it and never impersonates the browser.
        if wrong_origin {
            request = request.header("Origin", "https://unapproved.invalid");
        }
        let mut response = request.send_json(input).expect("fixture request failed");
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(128 * 1024)
            .read_to_vec()
            .expect("bounded fixture response");
        (
            status,
            serde_json::from_slice(&bytes).expect("fixture response JSON"),
        )
    }
}

#[test]
#[ignore = "Run only with live_native_market_history.py actual disposable Host worker fixture"]
fn actual_scoped_market_history() {
    assert_eq!(
        std::env::var("TALYX_NATIVE_DISPOSABLE_MARKET").as_deref(),
        Ok("yes")
    );
    let client = FixtureRead::new(&std::env::var("TALYX_NATIVE_MARKET_FIXTURE_URL").unwrap());
    let token = std::env::var("TALYX_NATIVE_MARKET_FIXTURE_GRANT").unwrap();
    let pending = std::env::var("TALYX_NATIVE_MARKET_FIXTURE_PENDING").unwrap();
    let unused = std::env::var("TALYX_NATIVE_MARKET_FIXTURE_UNUSED").unwrap();
    let expected: Value =
        serde_json::from_str(&std::env::var("TALYX_NATIVE_MARKET_FIXTURE_REQUEST").unwrap())
            .unwrap();
    let refused = |token: &str, body: &Value, origin: bool| {
        let (status, response) = client.request(token, body, origin);
        assert!((400..500).contains(&status), "unexpected status {status}");
        assert!(
            response.get("data").is_none(),
            "denied result must not disclose data"
        );
    };
    refused(&token, &expected, true);
    refused("wrong-fixture-capability", &expected, false);
    // Exact identity, no arbitrary instrument/series/capability, no stale
    // revision, no broad market stream, no writes or provider-fill request.
    for field in [
        "workspaceId",
        "snapshotId",
        "snapshotRevision",
        "chartId",
        "instrumentId",
        "chartSeriesId",
        "chartTimeframe",
        "chartPriceBasis",
        "chartAdjustment",
        "session",
        "bootId",
        "chartDigest",
        "marketDigest",
    ] {
        let mut altered = expected.clone();
        altered["scope"][field] = Value::String("wrong".into());
        refused(&token, &altered, false);
    }
    for field in ["chartRevision", "chartPid", "marketPid"] {
        let mut altered = expected.clone();
        altered["scope"][field] = Value::from(0);
        refused(&token, &altered, false);
    }
    let mut altered = expected.clone();
    altered["scope"]["orderBookSeries"]["capability"] = Value::String("ohlcv".into());
    refused(&token, &altered, false);
    for field in ["instrumentId", "seriesId"] {
        let mut altered = expected.clone();
        altered["scope"]["orderBookSeries"][field] = Value::String("foreign".into());
        refused(&token, &altered, false);
    }
    for op in [
        "market.write_data",
        "market.footprint_session",
        "market.session",
        "market.read_footprint",
        "market.read_series",
    ] {
        let mut altered = expected.clone();
        altered["operation"] = Value::String(op.into());
        refused(&token, &altered, false);
    }
    for (key, val) in [
        ("fill", Value::String("await".into())),
        ("limit", Value::from(5000)),
        ("end", Value::String("9999999999999999999".into())),
    ] {
        let mut altered = expected.clone();
        altered["range"][key] = val;
        refused(&token, &altered, false);
    }
    let mut altered = expected.clone();
    altered["extra"] = Value::Bool(true);
    refused(&token, &altered, false);
    let (status, result) = client.request(&token, &expected, false);
    assert_eq!(status, 200, "fixture response: {result}");
    assert_eq!(result["scope"], expected["scope"]);
    assert_eq!(result["operation"], "recorded_order_book");
    assert_eq!(
        result["data"]["instrumentId"],
        expected["scope"]["instrumentId"]
    );
    assert_eq!(
        result["data"]["seriesId"],
        expected["scope"]["orderBookSeries"]["seriesId"]
    );
    assert_eq!(
        result["data"]["fill"],
        serde_json::json!({"state":"skipped","problem":null})
    );
    assert_eq!(
        result["data"]["columns"]["time"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        result["data"]["columns"]["levels"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Do not parse/rebuild financial data here: original Market response stays
    // exact and independent Chart owns DTO parsing/cache and visual reducers.
    refused(&token, &expected, false); // one use
    // The actual provider read completes; harness opens a real ordinary Chart
    // stream while the response is held. No data may be published on revocation.
    let (status, result) = client.request(&pending, &expected, false);
    assert_eq!(status, 409);
    assert!(result.get("data").is_none());
    refused(&unused, &expected, false); // revoked lease: cannot start a new read
    println!(
        "Actual Host Market fixture returned 2 recorded rows exactly; all wrong-scope, write/live/paid-fill, replay and revoked delivery attempts refused"
    );
}
