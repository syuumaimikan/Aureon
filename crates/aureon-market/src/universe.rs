//! Tradable universe catalog.
//!
//! Aureon resolves *any* Yahoo-listed ticker on demand through
//! [`crate::search`], so this catalog is not the limit of what can be traded.
//! It is the curated, always-available set that powers the watchlists,
//! screeners, and bulk sync jobs without a network round trip.
//!
//! The JP block covers Nikkei 225 core and TOPIX large caps; the US block
//! covers the S&P 100 plus the most traded growth names. Anything outside
//! these lists is reachable via symbol search and cached once resolved.

use std::sync::OnceLock;

use aureon_core::{AssetClass, InstrumentId};
use serde::{Deserialize, Serialize};

use crate::instrument::MarketInstrument;

/// A market venue Aureon groups instruments by in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketVenue {
    /// Tokyo Stock Exchange (Prime / Standard / Growth).
    Tse,
    /// US listed equities and ETFs (NASDAQ / NYSE / NYSE Arca).
    Us,
    /// 24/7 crypto pairs.
    Crypto,
    /// Spot FX pairs.
    Forex,
    /// Cash indices.
    Index,
    /// Futures-backed commodities.
    Commodity,
}

impl MarketVenue {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Tse => "tse",
            Self::Us => "us",
            Self::Crypto => "crypto",
            Self::Forex => "forex",
            Self::Index => "index",
            Self::Commodity => "commodity",
        }
    }

    /// Human label used by the frontend market picker.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Tse => "Japan (TSE)",
            Self::Us => "United States",
            Self::Crypto => "Crypto",
            Self::Forex => "Forex",
            Self::Index => "Indices",
            Self::Commodity => "Commodities",
        }
    }

    pub fn all() -> [Self; 6] {
        [
            Self::Tse,
            Self::Us,
            Self::Crypto,
            Self::Forex,
            Self::Index,
            Self::Commodity,
        ]
    }
}

/// A catalog row: the instrument plus venue and localized labels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: InstrumentId,
    pub venue: MarketVenue,
    pub display_name: String,
    /// Japanese display name when one is known, otherwise `display_name`.
    pub display_name_ja: String,
    pub sector: Option<String>,
    pub is_active: bool,
}

impl CatalogEntry {
    pub fn to_market_instrument(&self) -> MarketInstrument {
        MarketInstrument {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            is_active: self.is_active,
        }
    }
}

/// `symbol|english name|japanese name|sector`
const TSE_ROWS: &str = "\
7203|Toyota Motor|トヨタ自動車|Automobile
6758|Sony Group|ソニーグループ|Electronics
9984|SoftBank Group|ソフトバンクグループ|Communications
6861|Keyence|キーエンス|Precision
8306|Mitsubishi UFJ Financial Group|三菱UFJフィナンシャル・グループ|Banking
9432|Nippon Telegraph and Telephone|日本電信電話|Communications
6098|Recruit Holdings|リクルートホールディングス|Services
4063|Shin-Etsu Chemical|信越化学工業|Chemicals
8035|Tokyo Electron|東京エレクトロン|Semiconductor
6501|Hitachi|日立製作所|Electronics
7974|Nintendo|任天堂|Entertainment
9433|KDDI|KDDI|Communications
8058|Mitsubishi Corp|三菱商事|Trading
8001|Itochu|伊藤忠商事|Trading
8031|Mitsui and Co|三井物産|Trading
8316|Sumitomo Mitsui Financial Group|三井住友フィナンシャルグループ|Banking
8411|Mizuho Financial Group|みずほフィナンシャルグループ|Banking
4502|Takeda Pharmaceutical|武田薬品工業|Pharmaceutical
4519|Chugai Pharmaceutical|中外製薬|Pharmaceutical
4568|Daiichi Sankyo|第一三共|Pharmaceutical
6902|Denso|デンソー|Automobile parts
7267|Honda Motor|本田技研工業|Automobile
7201|Nissan Motor|日産自動車|Automobile
7269|Suzuki Motor|スズキ|Automobile
7270|Subaru|SUBARU|Automobile
6503|Mitsubishi Electric|三菱電機|Electronics
6702|Fujitsu|富士通|IT
6752|Panasonic Holdings|パナソニックホールディングス|Electronics
6954|Fanuc|ファナック|Machinery
6971|Kyocera|京セラ|Electronics
6981|Murata Manufacturing|村田製作所|Electronics
6367|Daikin Industries|ダイキン工業|Machinery
6273|SMC|SMC|Machinery
6857|Advantest|アドバンテスト|Semiconductor
6920|Lasertec|レーザーテック|Semiconductor
4661|Oriental Land|オリエンタルランド|Entertainment
9983|Fast Retailing|ファーストリテイリング|Retail
3382|Seven and i Holdings|セブン&アイ・ホールディングス|Retail
8267|Aeon|イオン|Retail
2914|Japan Tobacco|日本たばこ産業|Food
2502|Asahi Group Holdings|アサヒグループホールディングス|Beverage
2503|Kirin Holdings|キリンホールディングス|Beverage
2801|Kikkoman|キッコーマン|Food
2802|Ajinomoto|味の素|Food
4452|Kao|花王|Household
4911|Shiseido|資生堂|Cosmetics
4901|Fujifilm Holdings|富士フイルムホールディングス|Chemicals
4021|Nissan Chemical|日産化学|Chemicals
4188|Mitsubishi Chemical Group|三菱ケミカルグループ|Chemicals
3407|Asahi Kasei|旭化成|Chemicals
5401|Nippon Steel|日本製鉄|Steel
5411|JFE Holdings|JFEホールディングス|Steel
5108|Bridgestone|ブリヂストン|Tires
5020|ENEOS Holdings|ENEOSホールディングス|Energy
1605|Inpex|INPEX|Energy
9501|Tokyo Electric Power|東京電力ホールディングス|Utilities
9503|Kansai Electric Power|関西電力|Utilities
9531|Tokyo Gas|東京ガス|Utilities
9020|East Japan Railway|東日本旅客鉄道|Transport
9022|Central Japan Railway|東海旅客鉄道|Transport
9021|West Japan Railway|西日本旅客鉄道|Transport
9101|Nippon Yusen|日本郵船|Shipping
9104|Mitsui O.S.K. Lines|商船三井|Shipping
9107|Kawasaki Kisen|川崎汽船|Shipping
9202|ANA Holdings|ANAホールディングス|Airlines
9201|Japan Airlines|日本航空|Airlines
8801|Mitsui Fudosan|三井不動産|Real estate
8802|Mitsubishi Estate|三菱地所|Real estate
8830|Sumitomo Realty|住友不動産|Real estate
1925|Daiwa House Industry|大和ハウス工業|Construction
1928|Sekisui House|積水ハウス|Construction
1801|Taisei|大成建設|Construction
1802|Obayashi|大林組|Construction
1812|Kajima|鹿島建設|Construction
8766|Tokio Marine Holdings|東京海上ホールディングス|Insurance
8750|Dai-ichi Life Holdings|第一生命ホールディングス|Insurance
8630|Sompo Holdings|SOMPOホールディングス|Insurance
8591|ORIX|オリックス|Finance
8604|Nomura Holdings|野村ホールディングス|Securities
8601|Daiwa Securities Group|大和証券グループ本社|Securities
8697|Japan Exchange Group|日本取引所グループ|Finance
4755|Rakuten Group|楽天グループ|E-commerce
4689|LY Corporation|LINEヤフー|Internet
3659|Nexon|ネクソン|Gaming
9766|Konami Group|コナミグループ|Gaming
9684|Square Enix Holdings|スクウェア・エニックス・ホールディングス|Gaming
7832|Bandai Namco Holdings|バンダイナムコホールディングス|Entertainment
6178|Japan Post Holdings|日本郵政|Services
7182|Japan Post Bank|ゆうちょ銀行|Banking
7181|Japan Post Insurance|かんぽ生命保険|Insurance
4307|Nomura Research Institute|野村総合研究所|IT
9613|NTT Data Group|NTTデータグループ|IT
2432|DeNA|ディー・エヌ・エー|Internet
4385|Mercari|メルカリ|E-commerce
4478|Freee|freee|Software
6146|Disco|ディスコ|Semiconductor
6723|Renesas Electronics|ルネサスエレクトロニクス|Semiconductor
6963|Rohm|ローム|Semiconductor
6762|TDK|TDK|Electronics
6645|Omron|オムロン|Electronics
7741|Hoya|HOYA|Precision
7733|Olympus|オリンパス|Precision
7751|Canon|キヤノン|Precision
6988|Nitto Denko|日東電工|Chemicals
4543|Terumo|テルモ|Medical
4523|Eisai|エーザイ|Pharmaceutical
4578|Otsuka Holdings|大塚ホールディングス|Pharmaceutical
4507|Shionogi|塩野義製薬|Pharmaceutical
2413|M3|エムスリー|Healthcare IT
6532|BayCurrent|ベイカレント|Consulting
2181|Persol Holdings|パーソルホールディングス|Services
6871|Nihon Kohden|日本光電工業|Medical
7011|Mitsubishi Heavy Industries|三菱重工業|Machinery
7012|Kawasaki Heavy Industries|川崎重工業|Machinery
7013|IHI|IHI|Machinery
6301|Komatsu|小松製作所|Machinery
6326|Kubota|クボタ|Machinery
6113|Amada|アマダ|Machinery
5802|Sumitomo Electric Industries|住友電気工業|Electronics
5803|Fujikura|フジクラ|Electronics
3861|Oji Holdings|王子ホールディングス|Paper
3402|Toray Industries|東レ|Chemicals
";

/// `symbol|english name|japanese name|sector|exchange`
const US_ROWS: &str = "\
AAPL|Apple|アップル|Technology|NASDAQ
MSFT|Microsoft|マイクロソフト|Technology|NASDAQ
NVDA|NVIDIA|エヌビディア|Semiconductor|NASDAQ
GOOGL|Alphabet Class A|アルファベット|Technology|NASDAQ
AMZN|Amazon.com|アマゾン|E-commerce|NASDAQ
META|Meta Platforms|メタ・プラットフォームズ|Technology|NASDAQ
TSLA|Tesla|テスラ|Automobile|NASDAQ
AVGO|Broadcom|ブロードコム|Semiconductor|NASDAQ
BRK-B|Berkshire Hathaway Class B|バークシャー・ハサウェイ|Conglomerate|NYSE
LLY|Eli Lilly|イーライリリー|Pharmaceutical|NYSE
JPM|JPMorgan Chase|JPモルガン・チェース|Banking|NYSE
V|Visa|ビザ|Payments|NYSE
XOM|Exxon Mobil|エクソンモービル|Energy|NYSE
UNH|UnitedHealth Group|ユナイテッドヘルス|Healthcare|NYSE
MA|Mastercard|マスターカード|Payments|NYSE
PG|Procter and Gamble|プロクター・アンド・ギャンブル|Consumer|NYSE
JNJ|Johnson and Johnson|ジョンソン・エンド・ジョンソン|Pharmaceutical|NYSE
HD|Home Depot|ホーム・デポ|Retail|NYSE
COST|Costco Wholesale|コストコ|Retail|NASDAQ
ABBV|AbbVie|アッヴィ|Pharmaceutical|NYSE
MRK|Merck|メルク|Pharmaceutical|NYSE
CVX|Chevron|シェブロン|Energy|NYSE
AMD|Advanced Micro Devices|AMD|Semiconductor|NASDAQ
PEP|PepsiCo|ペプシコ|Beverage|NASDAQ
KO|Coca-Cola|コカ・コーラ|Beverage|NYSE
ADBE|Adobe|アドビ|Software|NASDAQ
WMT|Walmart|ウォルマート|Retail|NYSE
CRM|Salesforce|セールスフォース|Software|NYSE
BAC|Bank of America|バンク・オブ・アメリカ|Banking|NYSE
NFLX|Netflix|ネットフリックス|Entertainment|NASDAQ
TMO|Thermo Fisher Scientific|サーモフィッシャー|Healthcare|NYSE
ACN|Accenture|アクセンチュア|Consulting|NYSE
LIN|Linde|リンデ|Chemicals|NASDAQ
MCD|McDonalds|マクドナルド|Restaurant|NYSE
CSCO|Cisco Systems|シスコシステムズ|Networking|NASDAQ
ABT|Abbott Laboratories|アボット|Healthcare|NYSE
ORCL|Oracle|オラクル|Software|NYSE
DHR|Danaher|ダナハー|Healthcare|NYSE
INTC|Intel|インテル|Semiconductor|NASDAQ
WFC|Wells Fargo|ウェルズ・ファーゴ|Banking|NYSE
TXN|Texas Instruments|テキサス・インスツルメンツ|Semiconductor|NASDAQ
VZ|Verizon Communications|ベライゾン|Communications|NYSE
QCOM|Qualcomm|クアルコム|Semiconductor|NASDAQ
PM|Philip Morris International|フィリップ・モリス|Tobacco|NYSE
NKE|Nike|ナイキ|Apparel|NYSE
INTU|Intuit|インテュイット|Software|NASDAQ
AMGN|Amgen|アムジェン|Biotech|NASDAQ
UNP|Union Pacific|ユニオン・パシフィック|Transport|NYSE
IBM|IBM|IBM|Technology|NYSE
CAT|Caterpillar|キャタピラー|Machinery|NYSE
GE|GE Aerospace|GEエアロスペース|Aerospace|NYSE
BA|Boeing|ボーイング|Aerospace|NYSE
HON|Honeywell International|ハネウェル|Conglomerate|NASDAQ
SBUX|Starbucks|スターバックス|Restaurant|NASDAQ
GS|Goldman Sachs|ゴールドマン・サックス|Banking|NYSE
MS|Morgan Stanley|モルガン・スタンレー|Banking|NYSE
BLK|BlackRock|ブラックロック|Asset management|NYSE
AXP|American Express|アメリカン・エキスプレス|Payments|NYSE
NOW|ServiceNow|サービスナウ|Software|NYSE
UBER|Uber Technologies|ウーバー|Mobility|NYSE
PYPL|PayPal Holdings|ペイパル|Payments|NASDAQ
MU|Micron Technology|マイクロン・テクノロジー|Semiconductor|NASDAQ
LRCX|Lam Research|ラムリサーチ|Semiconductor|NASDAQ
AMAT|Applied Materials|アプライド・マテリアルズ|Semiconductor|NASDAQ
KLAC|KLA Corporation|KLA|Semiconductor|NASDAQ
ARM|Arm Holdings|アーム|Semiconductor|NASDAQ
PLTR|Palantir Technologies|パランティア|Software|NASDAQ
SNOW|Snowflake|スノーフレーク|Software|NYSE
SHOP|Shopify|ショッピファイ|E-commerce|NYSE
COIN|Coinbase Global|コインベース|Crypto|NASDAQ
MSTR|MicroStrategy|マイクロストラテジー|Software|NASDAQ
RIVN|Rivian Automotive|リビアン|Automobile|NASDAQ
LCID|Lucid Group|ルーシッド|Automobile|NASDAQ
F|Ford Motor|フォード|Automobile|NYSE
GM|General Motors|ゼネラルモーターズ|Automobile|NYSE
DIS|Walt Disney|ウォルト・ディズニー|Entertainment|NYSE
T|AT and T|AT&T|Communications|NYSE
PFE|Pfizer|ファイザー|Pharmaceutical|NYSE
BMY|Bristol-Myers Squibb|ブリストル・マイヤーズ|Pharmaceutical|NYSE
GILD|Gilead Sciences|ギリアド・サイエンシズ|Biotech|NASDAQ
MRNA|Moderna|モデルナ|Biotech|NASDAQ
REGN|Regeneron Pharmaceuticals|リジェネロン|Biotech|NASDAQ
VRTX|Vertex Pharmaceuticals|バーテックス|Biotech|NASDAQ
ISRG|Intuitive Surgical|インテュイティブ・サージカル|Medical|NASDAQ
BKNG|Booking Holdings|ブッキング|Travel|NASDAQ
ABNB|Airbnb|エアビーアンドビー|Travel|NASDAQ
DASH|DoorDash|ドアダッシュ|Services|NASDAQ
SPOT|Spotify Technology|スポティファイ|Entertainment|NYSE
PANW|Palo Alto Networks|パロアルトネットワークス|Security|NASDAQ
CRWD|CrowdStrike Holdings|クラウドストライク|Security|NASDAQ
ZS|Zscaler|ゼットスケーラー|Security|NASDAQ
DDOG|Datadog|データドッグ|Software|NASDAQ
NET|Cloudflare|クラウドフレア|Software|NYSE
MDB|MongoDB|モンゴDB|Software|NASDAQ
TEAM|Atlassian|アトラシアン|Software|NASDAQ
WDAY|Workday|ワークデイ|Software|NASDAQ
ADSK|Autodesk|オートデスク|Software|NASDAQ
EA|Electronic Arts|エレクトロニック・アーツ|Gaming|NASDAQ
TTWO|Take-Two Interactive|テイクツー|Gaming|NASDAQ
RBLX|Roblox|ロブロックス|Gaming|NYSE
";

/// `symbol|english name|japanese name|asset class|exchange`
const OTHER_ROWS: &str = "\
BTCUSD|Bitcoin / US Dollar|ビットコイン|crypto|
ETHUSD|Ethereum / US Dollar|イーサリアム|crypto|
SOLUSD|Solana / US Dollar|ソラナ|crypto|
XRPUSD|XRP / US Dollar|リップル|crypto|
BNBUSD|BNB / US Dollar|BNB|crypto|
ADAUSD|Cardano / US Dollar|カルダノ|crypto|
DOGEUSD|Dogecoin / US Dollar|ドージコイン|crypto|
AVAXUSD|Avalanche / US Dollar|アバランチ|crypto|
DOTUSD|Polkadot / US Dollar|ポルカドット|crypto|
LINKUSD|Chainlink / US Dollar|チェーンリンク|crypto|
LTCUSD|Litecoin / US Dollar|ライトコイン|crypto|
BCHUSD|Bitcoin Cash / US Dollar|ビットコインキャッシュ|crypto|
ATOMUSD|Cosmos / US Dollar|コスモス|crypto|
UNIUSD|Uniswap / US Dollar|ユニスワップ|crypto|
SPY|SPDR S and P 500 ETF Trust|SPDR S&P500 ETF|etf|NYSEARCA
QQQ|Invesco QQQ Trust|インベスコQQQ|etf|NASDAQ
VOO|Vanguard S and P 500 ETF|バンガードS&P500|etf|NYSEARCA
VTI|Vanguard Total Stock Market ETF|バンガード全米株式|etf|NYSEARCA
IWM|iShares Russell 2000 ETF|iシェアーズ ラッセル2000|etf|NYSEARCA
DIA|SPDR Dow Jones Industrial Average ETF|SPDR ダウ工業株30種|etf|NYSEARCA
GLD|SPDR Gold Shares|SPDR ゴールド|etf|NYSEARCA
SLV|iShares Silver Trust|iシェアーズ シルバー|etf|NYSEARCA
TLT|iShares 20+ Year Treasury Bond ETF|iシェアーズ 米国債20年超|etf|NASDAQ
SOXX|iShares Semiconductor ETF|iシェアーズ 半導体|etf|NASDAQ
ARKK|ARK Innovation ETF|ARK イノベーション|etf|NYSEARCA
EWJ|iShares MSCI Japan ETF|iシェアーズ MSCI ジャパン|etf|NYSEARCA
1306|NEXT FUNDS TOPIX ETF|NEXT FUNDS TOPIX連動型上場投信|etf|TSE
1321|NEXT FUNDS Nikkei 225 ETF|NEXT FUNDS 日経225連動型上場投信|etf|TSE
1570|NEXT FUNDS Nikkei 225 Leveraged ETF|NEXT FUNDS 日経平均レバレッジ上場投信|etf|TSE
USDJPY|US Dollar / Japanese Yen|米ドル/円|forex|
EURUSD|Euro / US Dollar|ユーロ/米ドル|forex|
GBPUSD|British Pound / US Dollar|英ポンド/米ドル|forex|
EURJPY|Euro / Japanese Yen|ユーロ/円|forex|
AUDUSD|Australian Dollar / US Dollar|豪ドル/米ドル|forex|
USDCHF|US Dollar / Swiss Franc|米ドル/スイスフラン|forex|
USDCAD|US Dollar / Canadian Dollar|米ドル/カナダドル|forex|
GBPJPY|British Pound / Japanese Yen|英ポンド/円|forex|
SPX|S and P 500 Index|S&P500種指数|index|SP
NDX|Nasdaq 100 Index|ナスダック100指数|index|NASDAQ
DJI|Dow Jones Industrial Average|ダウ工業株30種平均|index|NYSE
N225|Nikkei 225|日経平均株価|index|TSE
VIX|CBOE Volatility Index|VIX指数|index|CBOE
XAUUSD|Gold Spot / US Dollar|金/米ドル|commodity|
XAGUSD|Silver Spot / US Dollar|銀/米ドル|commodity|
WTI|WTI Crude Oil|WTI原油|commodity|
NGAS|Natural Gas|天然ガス|commodity|
";

fn parse_catalog() -> Vec<CatalogEntry> {
    let mut entries = Vec::new();

    for line in TSE_ROWS.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() < 4 {
            continue;
        }
        // TSE codes are four alphanumeric characters; skip anything else.
        if fields[0].len() != 4 || !fields[0].chars().all(|value| value.is_ascii_alphanumeric()) {
            continue;
        }
        entries.push(CatalogEntry {
            id: InstrumentId::new(fields[0], AssetClass::Stock).with_exchange("TSE"),
            venue: MarketVenue::Tse,
            display_name: fields[1].to_string(),
            display_name_ja: fields[2].to_string(),
            sector: Some(fields[3].to_string()),
            is_active: true,
        });
    }

    for line in US_ROWS.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() < 5 {
            continue;
        }
        entries.push(CatalogEntry {
            id: InstrumentId::new(fields[0], AssetClass::Stock).with_exchange(fields[4]),
            venue: MarketVenue::Us,
            display_name: fields[1].to_string(),
            display_name_ja: fields[2].to_string(),
            sector: Some(fields[3].to_string()),
            is_active: true,
        });
    }

    for line in OTHER_ROWS.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() < 5 {
            continue;
        }
        let Ok(asset_class) = fields[3].parse::<AssetClass>() else {
            continue;
        };
        let mut id = InstrumentId::new(fields[0], asset_class);
        if !fields[4].trim().is_empty() {
            id = id.with_exchange(fields[4]);
        }
        let venue = match asset_class {
            AssetClass::Crypto => MarketVenue::Crypto,
            AssetClass::Forex => MarketVenue::Forex,
            AssetClass::Index => MarketVenue::Index,
            AssetClass::Commodity => MarketVenue::Commodity,
            AssetClass::Etf | AssetClass::Stock => {
                if fields[4].eq_ignore_ascii_case("TSE") {
                    MarketVenue::Tse
                } else {
                    MarketVenue::Us
                }
            }
        };
        entries.push(CatalogEntry {
            id,
            venue,
            display_name: fields[1].to_string(),
            display_name_ja: fields[2].to_string(),
            sector: None,
            is_active: true,
        });
    }

    entries
}

fn catalog() -> &'static Vec<CatalogEntry> {
    static CATALOG: OnceLock<Vec<CatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(parse_catalog)
}

/// Every curated instrument Aureon ships with.
pub fn full_catalog() -> &'static [CatalogEntry] {
    catalog().as_slice()
}

/// Curated instruments for one venue.
pub fn catalog_for_venue(venue: MarketVenue) -> Vec<&'static CatalogEntry> {
    catalog()
        .iter()
        .filter(|entry| entry.venue == venue)
        .collect()
}

/// Case-insensitive lookup by symbol, optionally narrowed by exchange.
pub fn find_symbol(symbol: &str, exchange: Option<&str>) -> Option<&'static CatalogEntry> {
    let symbol = symbol.trim().to_ascii_uppercase();
    let exchange = exchange.map(|value| value.trim().to_ascii_uppercase());
    catalog().iter().find(|entry| {
        entry.id.symbol == symbol
            && exchange
                .as_ref()
                .map(|value| entry.id.exchange.as_deref() == Some(value.as_str()))
                .unwrap_or(true)
    })
}

/// Substring match over symbol and both localized names, best matches first.
pub fn search_catalog(query: &str, limit: usize) -> Vec<&'static CatalogEntry> {
    search_catalog_in_sector(query, None, limit)
}

/// Search the catalog, optionally within one sector.
///
/// The sector narrows the set *before* ranking rather than after. Filtering
/// afterwards means an empty query returns the first `limit` entries of the
/// whole catalog and then discards almost all of them — a sector with
/// seventeen members would show one or two, which reads as a sector that is
/// nearly empty rather than as a filter applied in the wrong order.
pub fn search_catalog_in_sector(
    query: &str,
    sector: Option<&str>,
    limit: usize,
) -> Vec<&'static CatalogEntry> {
    let trimmed = query.trim();
    let needle = trimmed.to_ascii_lowercase();

    let in_sector = |entry: &&'static CatalogEntry| match sector {
        Some(wanted) => entry
            .sector
            .as_deref()
            .is_some_and(|value| value.eq_ignore_ascii_case(wanted)),
        None => true,
    };

    if needle.is_empty() {
        return catalog().iter().filter(in_sector).take(limit).collect();
    }

    let mut scored: Vec<(u8, &'static CatalogEntry)> = catalog()
        .iter()
        .filter(in_sector)
        .filter_map(|entry| {
            let symbol = entry.id.symbol.to_ascii_lowercase();
            let name = entry.display_name.to_ascii_lowercase();
            if symbol == needle {
                Some((0, entry))
            } else if symbol.starts_with(&needle) {
                Some((1, entry))
            } else if name.starts_with(&needle) {
                Some((2, entry))
            } else if name.contains(&needle) || entry.display_name_ja.contains(trimmed) {
                Some((3, entry))
            } else {
                None
            }
        })
        .collect();

    scored.sort_by_key(|(rank, _)| *rank);
    scored
        .into_iter()
        .take(limit)
        .map(|(_, entry)| entry)
        .collect()
}

/// Backwards-compatible view used by the seeding and sync paths.
pub fn catalog_as_market_instruments() -> Vec<MarketInstrument> {
    catalog()
        .iter()
        .map(CatalogEntry::to_market_instrument)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_covers_every_venue() {
        for venue in MarketVenue::all() {
            assert!(
                !catalog_for_venue(venue).is_empty(),
                "venue {venue:?} has no instruments"
            );
        }
    }

    #[test]
    fn japanese_stocks_carry_tse_exchange() {
        let toyota = find_symbol("7203", None).expect("Toyota should be catalogued");
        assert_eq!(toyota.id.exchange.as_deref(), Some("TSE"));
        assert_eq!(toyota.venue, MarketVenue::Tse);
        assert_eq!(toyota.display_name_ja, "トヨタ自動車");
    }

    #[test]
    fn search_prefers_exact_symbol_match() {
        let results = search_catalog("AAPL", 5);
        assert_eq!(
            results.first().map(|entry| entry.id.symbol.as_str()),
            Some("AAPL")
        );
    }

    #[test]
    fn search_matches_japanese_names() {
        let results = search_catalog("ソニー", 5);
        assert!(results.iter().any(|entry| entry.id.symbol == "6758"));
    }

    #[test]
    fn catalog_has_no_duplicate_instruments() {
        let mut seen = std::collections::HashSet::new();
        for entry in full_catalog() {
            assert!(
                seen.insert((entry.id.symbol.clone(), entry.id.exchange.clone())),
                "duplicate catalog entry for {}",
                entry.id.symbol
            );
        }
    }
}

/// Every sector the catalog uses, with how many instruments carry it.
///
/// Derived from the catalog rather than hard-coded, so a sector cannot appear
/// in a filter that matches nothing — an empty result from a filter the app
/// itself offered reads as a broken search.
pub fn sectors() -> Vec<(String, usize)> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();

    for entry in full_catalog() {
        if let Some(sector) = entry.sector.as_ref() {
            *counts.entry(sector.clone()).or_insert(0) += 1;
        }
    }

    // Commonest first: the sectors a user is most likely to want are the ones
    // with the most to show.
    let mut ordered: Vec<(String, usize)> = counts.into_iter().collect();
    ordered.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    ordered
}

#[cfg(test)]
mod sector_tests {
    use super::*;

    #[test]
    fn the_catalog_reports_sectors_it_actually_uses() {
        let sectors = sectors();
        assert!(!sectors.is_empty());

        // Every listed sector matches at least one instrument. A filter the
        // app offers that returns nothing reads as a broken search.
        for (name, count) in &sectors {
            assert!(*count > 0, "{name} was listed with no instruments");
            assert!(
                full_catalog()
                    .iter()
                    .any(|entry| entry.sector.as_deref() == Some(name.as_str())),
                "{name} matches nothing in the catalog"
            );
        }
    }

    #[test]
    fn sectors_are_listed_commonest_first() {
        let sectors = sectors();
        for pair in sectors.windows(2) {
            assert!(pair[0].1 >= pair[1].1, "{:?} before {:?}", pair[0], pair[1]);
        }
    }

    #[test]
    fn both_markets_contribute_sectors() {
        // A sector list built from only the US block would silently make the
        // filter useless for Japanese equities.
        let names: Vec<String> = sectors().into_iter().map(|(name, _)| name).collect();
        assert!(names.iter().any(|name| name == "Technology"), "{names:?}");
        assert!(names.iter().any(|name| name == "Automobile"), "{names:?}");
    }
}
