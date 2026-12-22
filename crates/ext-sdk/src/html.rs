use scraper::{ElementRef, Html, Selector};
use url::Url;

/// Parse a CSS selector safely, returning `None` if invalid.
pub fn selector(css: &str) -> Option<Selector> {
    Selector::parse(css).ok()
}

/// Extract normalized whitespace-trimmed text from an element.
pub fn text_of(el: ElementRef<'_>) -> String {
    el.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Select the first matching element in a document and return its trimmed text.
pub fn select_text(doc: &Html, css: &str) -> Option<String> {
    let sel = selector(css)?;
    let el = doc.select(&sel).next()?;
    let text = text_of(el);
    if text.is_empty() { None } else { Some(text) }
}

/// Select the first matching element inside a parent element and return its trimmed text.
pub fn select_el_text(parent: ElementRef<'_>, css: &str) -> Option<String> {
    let sel = selector(css)?;
    let el = parent.select(&sel).next()?;
    let text = text_of(el);
    if text.is_empty() { None } else { Some(text) }
}

/// Select an attribute from the first matching element inside a parent element.
pub fn select_el_attr(parent: ElementRef<'_>, css: &str, attr: &str) -> Option<String> {
    let sel = selector(css)?;
    let el = parent.select(&sel).next()?;
    el.value()
        .attr(attr)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Extract image URL handling lazy-loading attributes common in Madara & MangaThemesia sites.
pub fn extract_image_url(el: ElementRef<'_>, base_url: &str) -> Option<String> {
    let attrs = [
        "data-src",
        "data-lazy-src",
        "data-cfsrc",
        "data-original",
        "src",
    ];
    for attr in attrs {
        if let Some(val) = el.value().attr(attr).map(str::trim)
            && !val.is_empty()
            && !val.starts_with("data:image")
        {
            return resolve_url(base_url, val);
        }
    }
    if let Some(srcset) = el.value().attr("srcset").or_else(|| el.value().attr("data-srcset")) {
        let first = srcset
            .split(',')
            .next()
            .and_then(|entry| entry.split_whitespace().next())
            .map(str::trim);
        if let Some(val) = first
            && !val.is_empty()
            && !val.starts_with("data:image")
        {
            return resolve_url(base_url, val);
        }
    }
    None
}

/// Resolve a relative or protocol-relative URL against `base_url`.
pub fn resolve_url(base_url: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    let base = Url::parse(base_url).ok()?;
    base.join(href).ok().map(|u| u.to_string())
}

/// Parse a floating-point chapter number from a chapter title such as "Chapter 12.5" or "الفصل 45".
pub fn parse_chapter_number(title: &str) -> Option<f32> {
    let mut current = String::new();
    let mut found = Vec::new();
    for ch in title.chars() {
        if ch.is_ascii_digit() || (ch == '.' && !current.is_empty() && !current.contains('.')) {
            current.push(ch);
        } else if !current.is_empty() {
            if let Ok(num) = current.trim_end_matches('.').parse::<f32>() {
                found.push(num);
            }
            current.clear();
        }
    }
    if !current.is_empty()
        && let Ok(num) = current.trim_end_matches('.').parse::<f32>()
    {
        found.push(num);
    }
    found.into_iter().next()
}

/// Parse an ISO-8601 / RFC-3339 date or datetime string (e.g. `2025-12-24T15:30:00Z`,
/// `2025-12-24T15:30:00+03:00`, or `2025-12-24`) into Unix epoch milliseconds.
/// Safe on arbitrary UTF-8 input (never panics on non-ASCII byte boundaries).
pub fn parse_iso_date_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 10 || !bytes[..10].is_ascii() {
        return None;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;

    let (hour, min, sec, tz_offset_secs) =
        if bytes.len() >= 19 && matches!(bytes[10], b'T' | b't' | b' ') && bytes[..19].is_ascii() {
            if bytes[13] != b':' || bytes[16] != b':' {
                return None;
            }
            let h: i64 = s.get(11..13)?.parse().ok()?;
            let m: i64 = s.get(14..16)?.parse().ok()?;
            let sc: i64 = s.get(17..19)?.parse().ok()?;
            let mut rest = s.get(19..)?;
            // Skip optional fractional seconds (e.g. `.123456`)
            if let Some(after_dot) = rest.strip_prefix('.') {
                let frac_len = after_dot
                    .bytes()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                rest = after_dot.get(frac_len..)?;
            }
            let tz_secs = parse_rfc3339_tz_offset(rest)?;
            (h, m, sc, tz_secs)
        } else {
            (0, 0, 0, 0)
        };

    let utc_ms = civil_to_epoch_ms(year, month, day, hour, min, sec)?;
    utc_ms.checked_sub(tz_offset_secs.checked_mul(1000)?)
}

fn parse_rfc3339_tz_offset(rest: &str) -> Option<i64> {
    let rest = rest.trim();
    if rest.is_empty() || rest.eq_ignore_ascii_case("Z") {
        return Some(0);
    }
    let bytes = rest.as_bytes();
    let sign: i64 = match bytes.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return Some(0),
    };
    let body = rest.get(1..)?;
    if !body.is_ascii() {
        return None;
    }
    let (h, m) = if body.len() >= 5 && body.as_bytes()[2] == b':' {
        (body.get(0..2)?.parse::<i64>().ok()?, body.get(3..5)?.parse::<i64>().ok()?)
    } else if body.len() >= 4 {
        (body.get(0..2)?.parse::<i64>().ok()?, body.get(2..4)?.parse::<i64>().ok()?)
    } else {
        return None;
    };
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return None;
    }
    Some(sign * (h * 3_600 + m * 60))
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(year) { 29 } else { 28 },
        _ => 0,
    }
}

fn civil_to_epoch_ms(year: i64, month: i64, day: i64, hour: i64, min: i64, sec: i64) -> Option<i64> {
    if !(1970..=2200).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=59).contains(&sec)
    {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days
        .checked_mul(86_400)?
        .checked_add(hour * 3_600)?
        .checked_add(min * 60)?
        .checked_add(sec)?;
    secs.checked_mul(1000)
}

fn normalize_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
            _ => c,
        })
        .collect()
}

fn month_from_name(token: &str) -> Option<i64> {
    let t = token.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    match t.as_str() {
        "jan" | "january" | "يناير" | "جانفي" => Some(1),
        "feb" | "february" | "فبراير" | "شباط" | "فيفري" => Some(2),
        "mar" | "march" | "مارس" | "آذار" | "اذار" => Some(3),
        "apr" | "april" | "أبريل" | "ابريل" | "نيسان" | "أفريل" => Some(4),
        "may" | "مايو" | "أيار" | "ايار" | "ماي" => Some(5),
        "jun" | "june" | "يونيو" | "حزيران" | "جوان" => Some(6),
        "jul" | "july" | "يوليو" | "تموز" | "جويلية" => Some(7),
        "aug" | "august" | "أغسطس" | "اغسطس" | "آب" | "اب" | "أوت" => Some(8),
        "sep" | "sept" | "september" | "سبتمبر" | "أيلول" | "ايلول" => Some(9),
        "oct" | "october" | "أكتوبر" | "اكتوبر" => Some(10),
        "nov" | "november" | "نوفمبر" => Some(11),
        "dec" | "december" | "ديسمبر" => Some(12),
        _ => None,
    }
}

/// Keiyoushi-grade chapter date parser supporting:
/// - ISO-8601 / RFC-3339 with timezone offsets (`2025-12-24T15:30:00+03:00`, `2025-12-24`)
/// - Arabic & English relative dates (`منذ 3 ساعات`, `منذ يومين`, `أمس`, `2 days ago`, `3h`, `5m`, `2d`)
/// - Arabic & English month names (`12 يناير 2025`, `Jan 12, 2025`, `12 كانون الثاني 2025`)
/// - Numeric `YYYY/MM/DD`, `DD/MM/YYYY`, `DD-MM-YYYY`, `DD.MM.YYYY`
pub fn parse_date_ms(raw: &str, now_ms: i64) -> Option<i64> {
    let cleaned = normalize_digits(raw).trim().to_string();
    if cleaned.is_empty() {
        return None;
    }

    // 1. ISO-8601 / RFC-3339
    if let Some(ms) = parse_iso_date_ms(&cleaned) {
        return Some(ms);
    }

    // 2. Relative dates (Arabic & English)
    let lower = cleaned.to_lowercase();
    if now_ms > 0 {
        const SEC: i64 = 1_000;
        const MIN: i64 = 60 * SEC;
        const HOUR: i64 = 60 * MIN;
        const DAY: i64 = 24 * HOUR;
        const WEEK: i64 = 7 * DAY;
        const MONTH: i64 = 30 * DAY;
        const YEAR: i64 = 365 * DAY;

        if lower.contains("just now") || lower == "now" || lower.contains("الآن") || lower.contains("الان") {
            return Some(now_ms);
        }
        if lower == "today" || lower.contains("اليوم") {
            return Some(now_ms);
        }
        if lower.contains("yesterday") || lower.contains("أمس") || lower.contains("امس") || lower.contains("البارحة") {
            return now_ms.checked_sub(DAY);
        }

        // Arabic dual forms
        if lower.contains("ثانيتين") {
            return now_ms.checked_sub(2 * SEC);
        }
        if lower.contains("دقيقتين") {
            return now_ms.checked_sub(2 * MIN);
        }
        if lower.contains("ساعتين") {
            return now_ms.checked_sub(2 * HOUR);
        }
        if lower.contains("يومين") {
            return now_ms.checked_sub(2 * DAY);
        }
        if lower.contains("أسبوعين") || lower.contains("اسبوعين") {
            return now_ms.checked_sub(2 * WEEK);
        }
        if lower.contains("شهرين") {
            return now_ms.checked_sub(2 * MONTH);
        }
        if lower.contains("سنتين") || lower.contains("عامين") {
            return now_ms.checked_sub(2 * YEAR);
        }

        // Compact shorthand like "3h", "5m", "2d", "1w", "30s"
        if lower.is_ascii() && lower.len() >= 2 && lower.len() <= 10 {
            let last = lower.as_bytes()[lower.len() - 1];
            if let Ok(n) = lower[..lower.len() - 1].trim().parse::<i64>() {
                let unit = match last {
                    b's' => Some(SEC),
                    b'm' => Some(MIN),
                    b'h' => Some(HOUR),
                    b'd' => Some(DAY),
                    b'w' => Some(WEEK),
                    _ => None,
                };
                if let Some(u) = unit {
                    return n.checked_mul(u).and_then(|delta| now_ms.checked_sub(delta));
                }
            }
        }

        // Relative with optional number (defaults to 1 for singular like "منذ ساعة" or "an hour ago")
        let is_relative = lower.contains("ago") || lower.contains("منذ") || lower.contains("قبل");
        if is_relative {
            let num: i64 = match lower
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
            {
                Some(digits) => digits.parse::<i64>().ok()?,
                None => 1,
            };

            let unit = if lower.contains("sec") || lower.contains("ثاني") || lower.contains("ثوان") {
                Some(SEC)
            } else if lower.contains("min") || lower.contains("دقيق") || lower.contains("دقائق") {
                Some(MIN)
            } else if lower.contains("hour") || lower.contains("hr") || lower.contains("ساع") {
                Some(HOUR)
            } else if lower.contains("day") || lower.contains("يوم") || lower.contains("أيام") || lower.contains("ايام") {
                Some(DAY)
            } else if lower.contains("week") || lower.contains("wk") || lower.contains("أسبوع") || lower.contains("اسبوع") || lower.contains("أسابيع") || lower.contains("اسابيع") {
                Some(WEEK)
            } else if lower.contains("month") || lower.contains("mo") || lower.contains("شهر") || lower.contains("أشهر") || lower.contains("اشهر") || lower.contains("شهور") {
                Some(MONTH)
            } else if lower.contains("year") || lower.contains("yr") || lower.contains("سنة") || lower.contains("سنه") || lower.contains("سنوات") || lower.contains("عام") {
                Some(YEAR)
            } else {
                None
            };
            if let Some(u) = unit {
                return num.checked_mul(u).and_then(|delta| now_ms.checked_sub(delta));
            }
        }
    }

    // 3. Multi-word Levantine/Iraqi Arabic months
    let levantine_month = if cleaned.contains("كانون الثاني") {
        Some(1)
    } else if cleaned.contains("تشرين الأول") || cleaned.contains("تشرين الاول") {
        Some(10)
    } else if cleaned.contains("تشرين الثاني") {
        Some(11)
    } else if cleaned.contains("كانون الأول") || cleaned.contains("كانون الاول") {
        Some(12)
    } else {
        None
    };

    // 4. Named month date ("Jan 12, 2025", "12 يناير 2025", "December 5, 2024")
    let tokens: Vec<&str> = cleaned
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '-' | '/' | '،'))
        .filter(|s| !s.is_empty())
        .collect();
    let month = levantine_month.or_else(|| tokens.iter().find_map(|t| month_from_name(t)));
    if let Some(m) = month {
        let nums: Vec<i64> = tokens.iter().filter_map(|t| t.parse::<i64>().ok()).collect();
        if let Some(&year) = nums.iter().find(|&&n| (1970..=2200).contains(&n)) {
            let day = nums
                .iter()
                .copied()
                .find(|&n| (1..=31).contains(&n) && n != year)
                .unwrap_or(1);
            return civil_to_epoch_ms(year, m, day, 0, 0, 0);
        }
    }

    // 5. Numeric dates: YYYY/MM/DD or DD/MM/YYYY or DD-MM-YYYY or DD.MM.YYYY
    let num_parts: Vec<i64> = cleaned
        .split(['/', '-', '.', ' '])
        .filter_map(|p| p.parse::<i64>().ok())
        .collect();
    if num_parts.len() >= 3 {
        let (a, b, c) = (num_parts[0], num_parts[1], num_parts[2]);
        if (1970..=2200).contains(&a) {
            return civil_to_epoch_ms(a, b, c, 0, 0, 0);
        } else if (1970..=2200).contains(&c) {
            let (day, month) = if b > 12 { (b, a) } else { (a, b) };
            return civil_to_epoch_ms(c, month, day, 0, 0, 0);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_dates_and_timezones() {
        assert_eq!(parse_iso_date_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso_date_ms("2025-01-01T12:30:00.000Z"),
            Some(1_735_734_600_000)
        );
        assert_eq!(
            parse_iso_date_ms("2025-01-01T15:30:00+03:00"),
            Some(1_735_734_600_000)
        );
        assert_eq!(parse_iso_date_ms("2025-01-01"), Some(1_735_689_600_000));
        // Invalid calendar dates & UTF-8 safety
        assert_eq!(parse_iso_date_ms("2025-02-31"), None);
        assert_eq!(parse_iso_date_ms("2025-01-01T25:00:00Z"), None);
        assert_eq!(parse_iso_date_ms("منذ-ساعتين-طويلة"), None);
        assert_eq!(parse_iso_date_ms("not-a-date"), None);
    }

    #[test]
    fn parses_relative_and_named_dates() {
        let now = 1_700_000_000_000i64;
        assert_eq!(parse_date_ms("منذ 3 ساعات", now), Some(now - 3 * 3_600_000));
        assert_eq!(parse_date_ms("منذ ساعتين", now), Some(now - 2 * 3_600_000));
        assert_eq!(parse_date_ms("منذ ٥ أيام", now), Some(now - 5 * 86_400_000));
        assert_eq!(parse_date_ms("أمس", now), Some(now - 86_400_000));
        assert_eq!(parse_date_ms("2 days ago", now), Some(now - 2 * 86_400_000));
        assert_eq!(parse_date_ms("3h", now), Some(now - 3 * 3_600_000));
        assert_eq!(parse_date_ms("5m", now), Some(now - 5 * 60_000));
        assert_eq!(parse_date_ms("2d", now), Some(now - 2 * 86_400_000));
        assert_eq!(parse_date_ms("Jan 1, 2025", now), Some(1_735_689_600_000));
        assert_eq!(parse_date_ms("1 يناير 2025", now), Some(1_735_689_600_000));
        assert_eq!(parse_date_ms("01/01/2025", now), Some(1_735_689_600_000));
        assert_eq!(parse_date_ms("9999999999999999999 years ago", now), None);
    }

    #[test]
    fn parses_chapter_numbers() {
        assert_eq!(parse_chapter_number("الفصل 12.5 - البداية"), Some(12.5));
        assert_eq!(parse_chapter_number("Chapter 345"), Some(345.0));
    }
}
