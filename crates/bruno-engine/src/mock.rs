//! Random values for `{{$random...}}` placeholders. The names and formats
//! follow Bruno; the word lists are this project's own.

use rand::seq::IndexedRandom;
use rand::Rng;

use crate::time;

fn n(from: u64, to: u64) -> u64 {
    rand::rng().random_range(from..=to)
}
fn pick(list: &str) -> String {
    let words: Vec<_> = list.split('|').collect();
    words.choose(&mut rand::rng()).copied().unwrap_or_default().to_string()
}
fn chars(set: &str, len: u64) -> String {
    let set: Vec<char> = set.chars().collect();
    (0..len).filter_map(|_| set.choose(&mut rand::rng())).collect()
}
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
fn many(count: u64, sep: &str, f: impl Fn() -> String) -> String {
    (0..count).map(|_| f()).collect::<Vec<_>>().join(sep)
}

const DIGITS: &str = "0123456789";
const HEX: &str = "0123456789abcdef";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const ALNUM: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const FIRST: &str = "Ada|Alan|Amara|Benoit|Chen|Dalia|Elif|Farid|Grace|Hana|Ivan|Jonas|Keiko|Linus|Mina|Noor|Omar|Priya|Rosa|Tomas|Uma|Yara";
const LAST: &str = "Abbott|Bauer|Costa|Dubois|Eriksen|Fischer|Garcia|Hughes|Ito|Jansen|Kaur|Larsen|Moreau|Nguyen|Okafor|Petrov|Rossi|Silva|Tanaka|Weber";
const LOREM: &str = "lorem|ipsum|dolor|sit|amet|consectetur|adipiscing|elit|sed|eiusmod|tempor|incididunt|labore|magna|aliqua|veniam|nostrud|ullamco|laboris|nisi|commodo|consequat|aute|irure|velit|esse|cillum|fugiat|nulla|pariatur";
const COLOR: &str = "red|green|blue|yellow|purple|orange|pink|teal|white|black|gray|gold|silver|violet|indigo|cyan";
const COUNTRY: &str = "Argentina|Australia|Brazil|Canada|Chile|Denmark|Egypt|Finland|France|Germany|India|Ireland|Italy|Japan|Kenya|Mexico|Norway|Peru|Portugal|Spain|Sweden|Vietnam";
const CODE: &str = "AR|AU|BR|CA|CL|DK|EG|FI|FR|DE|IN|IE|IT|JP|KE|MX|NO|PE|PT|ES|SE|VN";
const CITY: &str = "Ashford|Brookhaven|Cedarville|Eastport|Fairview|Greenfield|Hillcrest|Lakewood|Milton|Northgate|Oakdale|Riverton|Springdale|Westbrook";
const ADJ: &str = "auxiliary|primary|back-end|digital|open-source|virtual|cross-platform|redundant|online|haptic|multi-byte|wireless|mobile|optical|solid state|neural";
const NOUN: &str = "driver|protocol|bandwidth|panel|microchip|program|port|card|array|interface|system|sensor|firewall|hard drive|pixel|alarm|feed|monitor|application|transmitter|bus|circuit|matrix";
const VERB: &str = "back up|bypass|hack|override|compress|copy|navigate|index|connect|generate|quantify|calculate|synthesize|input|transmit|program|reboot|parse";
const ING: &str = "backing up|bypassing|hacking|overriding|compressing|copying|navigating|indexing|connecting|generating|quantifying|calculating|synthesizing|transmitting|programming|parsing";
const ABBR: &str = "TCP|HTTP|SDD|RAM|GB|CSS|SSL|AGP|SQL|FTP|PCI|AI|ADP|RSS|XML|EXE|COM|HDD|THX|SMTP|SMS|USB|PNG|SAS|IB|SCSI|JSON|XSS|JBOD";
const MATERIAL: &str = "Bamboo|Bronze|Ceramic|Concrete|Cotton|Gold|Granite|Metal|Plastic|Rubber|Steel|Wooden";
const PRODUCT: &str = "Bike|Car|Chair|Computer|Gloves|Hat|Keyboard|Mouse|Pants|Shirt|Shoes|Soap|Table|Towels";
const PADJ: &str = "Awesome|Elegant|Fantastic|Generic|Handmade|Incredible|Intelligent|Licensed|Practical|Recycled|Refined|Rustic|Sleek|Small|Tasty";
const DEPT: &str = "Automotive|Baby|Beauty|Books|Clothing|Computers|Electronics|Games|Garden|Grocery|Health|Home|Jewelry|Kids|Movies|Music|Outdoors|Shoes|Sports|Tools|Toys";
const JOB_DESC: &str = "Central|Chief|Corporate|Customer|Direct|District|Dynamic|Forward|Future|Global|Internal|Investor|Lead|National|Principal|Regional|Senior";
const JOB_AREA: &str = "Accountability|Accounts|Applications|Assurance|Brand|Communications|Configuration|Data|Functionality|Group|Identity|Infrastructure|Integration|Marketing|Mobility|Operations|Quality|Research|Security|Usability|Web";
const JOB_TYPE: &str = "Administrator|Agent|Analyst|Architect|Assistant|Associate|Consultant|Coordinator|Designer|Developer|Director|Engineer|Executive|Manager|Officer|Planner|Producer|Specialist|Strategist|Supervisor|Technician";
const CATCH_ADJ: &str = "Adaptive|Automated|Balanced|Configurable|Customizable|Distributed|Ergonomic|Focused|Integrated|Managed|Networked|Open-source|Optimized|Persistent|Reactive|Robust|Seamless|Secured|Streamlined|Universal";
const CATCH_DESC: &str = "24/7|asynchronous|bi-directional|client-driven|cohesive|composite|context-sensitive|dynamic|fault-tolerant|holistic|incremental|modular|multi-state|object-oriented|real-time|scalable|stateless|transitional";
const CATCH_NOUN: &str = "ability|access|algorithm|alliance|architecture|archive|benchmark|capability|collaboration|database|definition|encoding|framework|hub|interface|model|open system|paradigm|portal|process improvement|protocol|solution|synergy|toolset|workforce";
const BUZZ_VERB: &str = "aggregate|benchmark|cultivate|deliver|deploy|embrace|enable|enhance|facilitate|grow|harness|implement|incentivize|innovate|integrate|iterate|leverage|maximize|orchestrate|scale|streamline|synthesize|transform|unleash";
const BUZZ_ADJ: &str = "agentic|bleeding-edge|clicks-and-mortar|collaborative|compelling|cross-media|decentralized|dynamic|frictionless|generative|granular|holistic|immersive|interactive|intuitive|mission-critical|next-generation|plug-and-play|proactive|scalable|seamless|sustainable|value-added";
const BUZZ_NOUN: &str = "applications|architectures|bandwidth|blockchains|channels|communities|content|deliverables|e-commerce|experiences|infrastructures|initiatives|interfaces|large language models|markets|methodologies|metrics|mindshare|models|networks|paradigms|partnerships|platforms|solutions|supply-chains|synergies|systems|technologies|users|web services";
const CURRENCY: &str = "AUD:Australian Dollar:$|BRL:Brazilian Real:R$|CAD:Canadian Dollar:$|CHF:Swiss Franc:CHF|CNY:Yuan Renminbi:¥|DKK:Danish Krone:kr|EUR:Euro:€|GBP:Pound Sterling:£|INR:Indian Rupee:₹|JPY:Yen:¥|KRW:Won:₩|MXN:Mexican Peso:$|NOK:Norwegian Krone:kr|PLN:Zloty:zł|SEK:Swedish Krona:kr|USD:US Dollar:$|VND:Dong:₫";
const EXT: &str = "pdf:application/pdf:application|mp3:audio/mpeg:audio|wav:audio/wav:audio|gif:image/gif:image|jpeg:image/jpeg:image|png:image/png:image|css:text/css:text|csv:text/csv:text|html:text/html:text|mp4:video/mp4:video|webm:video/webm:video|zip:application/zip:application|json:application/json:application|xml:application/xml:application";
const DIR: &str = "/bin|/etc|/home/user|/opt/bin|/opt/share|/private/tmp|/srv|/usr/lib|/usr/local/bin|/usr/share|/var/log|/var/tmp";

fn column(list: &str, i: usize) -> String {
    pick(list).split(':').nth(i).unwrap_or_default().to_string()
}
fn slugged(s: &str) -> String {
    s.replace(' ', "_").replace('-', "_").to_lowercase()
}
fn domain_word() -> String {
    format!("{}-{}", pick("bold|bright|calm|clever|eager|fair|gentle|grand|happy|kind|noble|proud|quick|quiet|swift|warm"), pick("apple|bridge|cloud|field|forest|garden|harbor|island|lantern|meadow|mountain|planet|river|stone|valley|window"))
}
fn suffix() -> String {
    pick("biz|com|info|name|net|org")
}
fn user() -> String {
    let (f, l) = (pick(FIRST), pick(LAST));
    match n(0, 2) {
        0 => format!("{f}_{l}{}", n(1, 99)),
        1 => format!("{f}.{l}"),
        _ => format!("{f}{}", n(1, 99)),
    }
}
fn ipv4() -> String {
    many(4, ".", || n(0, 255).to_string())
}
fn ipv6() -> String {
    many(8, ":", || chars(HEX, 4))
}
fn semver() -> String {
    many(3, ".", || n(0, 9).to_string())
}
fn phone() -> String {
    format!("({}{}) {}{}-{}", n(2, 9), chars(DIGITS, 2), n(2, 9), chars(DIGITS, 2), chars(DIGITS, 4))
}
fn street() -> String {
    format!("{} {}", pick(LAST), pick("Avenue|Circle|Court|Drive|Lane|Parkway|Place|Road|Street|Terrace|Way"))
}
fn decimal(limit: f64) -> String {
    let v = rand::rng().random_range(-limit..limit);
    bruno_lang::js::number_to_string((v * 1e4).round() / 1e4)
}
fn iban() -> String {
    let (bank, account) = (chars(DIGITS, 8), chars(DIGITS, 10));
    let digits = format!("{bank}{account}131400");
    let rest = digits.bytes().fold(0u64, |r, d| (r * 10 + u64::from(d - b'0')) % 97);
    format!("DE{:02}{bank}{account}", 98 - rest)
}
fn image() -> String {
    format!("https://picsum.photos/seed/{}/{}/{}", chars(ALNUM, 8), n(1, 4000), n(1, 4000))
}
fn category(name: &str) -> String {
    format!("https://loremflickr.com/{}/{}/{name}?lock={}", n(1, 4000), n(1, 4000), n(1, 9_999_999_999))
}
fn words() -> String {
    many(3, " ", || pick(LOREM))
}
fn sentence() -> String {
    capital(&many(n(3, 10), " ", || pick(LOREM))) + "."
}
fn paragraph() -> String {
    many(3, " ", sentence)
}
fn file(ext: String) -> String {
    format!("{}.{ext}", slugged(&words()))
}
fn days(from: i64, to: i64) -> String {
    time::iso(time::now_ms() + rand::rng().random_range(from * 86_400_000..to * 86_400_000))
}
fn company() -> String {
    match n(0, 2) {
        0 => format!("{} - {}", pick(LAST), pick(LAST)),
        1 => format!("{}, {} and {}", pick(LAST), pick(LAST), pick(LAST)),
        _ => format!("{} {}", pick(LAST), pick("Inc|LLC|Group|and Sons")),
    }
}

pub fn uuid() -> String {
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub fn nanoid(len: u64) -> String {
    chars("useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict", len)
}

/// The value for `{{$name}}`, or `None` when the name is unknown.
pub fn generate(name: &str) -> Option<String> {
    Some(match name {
        "guid" | "randomUUID" => uuid(),
        "timestamp" => (time::now_ms() / 1000).to_string(),
        "isoTimestamp" => time::iso(time::now_ms()),
        "randomNanoId" => nanoid(21),
        "randomAlphaNumeric" => chars(ALNUM, 1),
        "randomBoolean" => pick("true|false"),
        "randomInt" => n(0, 1000).to_string(),
        "randomColor" => pick(COLOR),
        "randomHexColor" => format!("#{}", chars(HEX, 6)),
        "randomAbbreviation" => pick(ABBR),
        "randomIP" => if n(0, 1) == 0 { ipv4() } else { ipv6() },
        "randomIPV4" => ipv4(),
        "randomIPV6" => ipv6(),
        "randomMACAddress" => many(6, ":", || chars(HEX, 2)),
        "randomPassword" => chars(&format!("{ALNUM}_"), 15),
        "randomLocale" | "randomCountryCode" => pick(CODE),
        "randomUserAgent" => format!("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.0.0.0 Safari/537.36", n(100, 140)),
        "randomProtocol" => pick("http|https"),
        "randomSemver" => semver(),
        "randomFirstName" => pick(FIRST),
        "randomLastName" => pick(LAST),
        "randomFullName" => format!("{} {}", pick(FIRST), pick(LAST)),
        "randomNamePrefix" => pick("Mr.|Mrs.|Ms.|Miss|Dr."),
        "randomNameSuffix" => pick("Jr.|Sr.|I|II|III|IV|V|MD|DDS|PhD|DVM"),
        "randomJobArea" => pick(JOB_AREA),
        "randomJobDescriptor" => pick(JOB_DESC),
        "randomJobTitle" => format!("{} {} {}", pick(JOB_DESC), pick(JOB_AREA), pick(JOB_TYPE)),
        "randomJobType" => pick(JOB_TYPE),
        "randomPhoneNumber" => phone(),
        "randomPhoneNumberExt" => format!("{} x{}", phone(), chars(DIGITS, 3)),
        "randomCity" => pick(CITY),
        "randomStreetName" => street(),
        "randomStreetAddress" => format!("{} {}", n(100, 99999), street()),
        "randomCountry" => pick(COUNTRY),
        "randomLatitude" => decimal(90.0),
        "randomLongitude" => decimal(180.0),
        "randomAvatarImage" => format!("https://avatars.githubusercontent.com/u/{}", n(1, 99_999_999)),
        "randomImageUrl" => image(),
        "randomAbstractImage" => category("abstract"),
        "randomAnimalsImage" => category("animals"),
        "randomBusinessImage" => category("business"),
        "randomCatsImage" => category("cats"),
        "randomCityImage" => category("city"),
        "randomFoodImage" => category("food"),
        "randomNightlifeImage" => category("nightlife"),
        "randomFashionImage" => category("fashion"),
        "randomPeopleImage" => category("people"),
        "randomNatureImage" => category("nature"),
        "randomSportsImage" => category("sports"),
        "randomTransportImage" => category("transport"),
        "randomImageDataUri" => {
            let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" baseProfile=\"full\" width=\"{0}\" height=\"{1}\"><rect width=\"100%\" height=\"100%\" fill=\"#{2}\"/></svg>", n(1, 4000), n(1, 4000), chars(HEX, 6));
            format!("data:image/svg+xml;charset=UTF-8,{}", crate::address::encode_component(&svg))
        }
        "randomBankAccount" => chars(DIGITS, 8),
        "randomBankAccountName" => format!("{} Account", pick("Checking|Savings|Money Market|Investment|Home Loan|Credit Card|Auto Loan|Personal Loan")),
        "randomCreditCardMask" => {
            let iban = iban();
            let (head, tail) = (&iban[..4], &iban[iban.len() - 2..]);
            format!("{head}{}{tail}", "*".repeat(iban.len() - 6))
        }
        "randomBankAccountBic" => format!("{}{}{}", chars(UPPER, 4), pick(CODE), chars(UPPER, 2)),
        "randomBankAccountIban" => iban(),
        "randomTransactionType" => pick("deposit|withdrawal|payment|invoice"),
        "randomCurrencyCode" => column(CURRENCY, 0),
        "randomCurrencyName" => column(CURRENCY, 1),
        "randomCurrencySymbol" => column(CURRENCY, 2),
        "randomBitcoin" => pick("1|3") + &chars("123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz", n(25, 33)),
        "randomCompanyName" | "randomCompanySuffix" => company(),
        "randomBs" => format!("{} {} {}", pick(BUZZ_VERB), pick(BUZZ_ADJ), pick(BUZZ_NOUN)),
        "randomBsAdjective" => pick(BUZZ_ADJ),
        "randomBsBuzz" => pick(BUZZ_VERB),
        "randomBsNoun" => pick(BUZZ_NOUN),
        "randomCatchPhrase" => format!("{} {} {}", pick(CATCH_ADJ), pick(CATCH_DESC), pick(CATCH_NOUN)),
        "randomCatchPhraseAdjective" => pick(CATCH_ADJ),
        "randomCatchPhraseDescriptor" => pick(CATCH_DESC),
        "randomCatchPhraseNoun" => pick(CATCH_NOUN),
        "randomDatabaseColumn" => pick("id|title|name|email|phone|token|group|category|password|comment|avatar|status|createdAt|updatedAt"),
        "randomDatabaseType" => pick("int|varchar|text|date|datetime|tinyint|time|timestamp|smallint|bigint|decimal|float|double|real|enum|set|geometry|point"),
        "randomDatabaseCollation" => pick("utf8_unicode_ci|utf8_general_ci|utf8_bin|ascii_bin|ascii_general_ci|cp1250_bin|cp1250_general_ci"),
        "randomDatabaseEngine" => pick("InnoDB|MyISAM|MEMORY|CSV|BLACKHOLE|ARCHIVE"),
        "randomDateFuture" => days(0, 365),
        "randomDatePast" => days(-365, 0),
        "randomDateRecent" => days(-1, 0),
        "randomWeekday" => pick("Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday"),
        "randomMonth" => pick("January|February|March|April|May|June|July|August|September|October|November|December"),
        "randomDomainName" => format!("{}.{}", domain_word(), suffix()),
        "randomDomainSuffix" => suffix(),
        "randomDomainWord" => domain_word(),
        "randomEmail" => format!("{}@{}", user(), pick("gmail.com|yahoo.com|hotmail.com")),
        "randomExampleEmail" => format!("{}@example.{}", user(), pick("com|net|org")),
        "randomUserName" => user(),
        "randomUrl" => format!("{}://{}.{}{}", pick("http|https"), domain_word(), suffix(), pick("/|")),
        "randomFileName" | "randomCommonFileName" => file(column(EXT, 0)),
        "randomFileType" | "randomCommonFileType" => column(EXT, 2),
        "randomFileExt" | "randomCommonFileExt" => column(EXT, 0),
        "randomFilePath" => format!("{}/{}", pick(DIR), file(column(EXT, 0))),
        "randomDirectoryPath" => pick(DIR),
        "randomMimeType" => column(EXT, 1),
        "randomPrice" => format!("{}.{}{}", n(1, 999), n(0, 9), pick("9|5|0")),
        "randomProduct" => pick(PRODUCT),
        "randomProductAdjective" => pick(PADJ),
        "randomProductMaterial" => pick(MATERIAL),
        "randomProductName" => format!("{} {} {}", pick(PADJ), pick(MATERIAL), pick(PRODUCT)),
        "randomDepartment" => pick(DEPT),
        "randomNoun" | "randomWord" => pick(NOUN),
        "randomVerb" => pick(VERB),
        "randomIngverb" => pick(ING),
        "randomAdjective" => pick(ADJ),
        "randomPhrase" => format!("Try to {} the {} {}, maybe it will {} the {} {}!", pick(VERB), pick(ABBR), pick(NOUN), pick(VERB), pick(ADJ), pick(NOUN)),
        "randomWords" | "randomLoremWords" => words(),
        "randomLoremWord" => pick(LOREM),
        "randomLoremSentence" => sentence(),
        "randomLoremSentences" => many(n(2, 6), " ", sentence),
        "randomLoremParagraph" => paragraph(),
        "randomLoremParagraphs" => many(3, "\n", paragraph),
        "randomLoremText" => many(n(1, 3), " ", paragraph),
        "randomLoremSlug" => words().replace(' ', "-"),
        "randomLoremLines" => many(n(1, 5), "\n", sentence),
        _ => return None,
    })
}
