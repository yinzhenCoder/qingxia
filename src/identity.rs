use chrono::{Datelike, Days, Local, Months, NaiveDate};
use rand::Rng;
use std::collections::HashMap;
use std::fmt::Write;

const MAX_COUNT: usize = 10_000;
const MAX_AGE: u32 = 120;

struct Region {
    labels: &'static [&'static str],
    codes: &'static [u32],
}

macro_rules! region_table {
    ($($province:literal { $($code:literal => $label:literal,)* })*) => {
        static PROVINCES: &[&str] = &["全国随机", $($province,)*];
        static REGION_GROUPS: &[Region] = &[$(
            Region {
                labels: &["该地区随机", $($label,)*],
                codes: &[$($code,)*],
            },
        )*];
        static ALL_CODES: &[u32] = &[$($($code,)*)*];
    };
}

include!("identity_regions.rs");

pub enum Gender {
    Any,
    Male,
    Female,
}

pub fn provinces() -> &'static [&'static str] {
    PROVINCES
}

pub fn districts(province: usize) -> &'static [&'static str] {
    if province == 0 {
        return &["全国随机"];
    }
    REGION_GROUPS
        .get(province - 1)
        .map_or(&[], |group| group.labels)
}

pub fn generate(
    province: usize,
    district: usize,
    gender: Gender,
    min_age: u32,
    max_age: u32,
    count: usize,
) -> Result<String, String> {
    generate_on(
        province,
        district,
        gender,
        min_age,
        max_age,
        count,
        Local::now().date_naive(),
    )
}

fn region_codes(province: usize, district: usize) -> Result<&'static [u32], String> {
    if province == 0 && district == 0 {
        return Ok(ALL_CODES);
    }
    let group = province
        .checked_sub(1)
        .and_then(|index| REGION_GROUPS.get(index))
        .ok_or("请选择有效的省级地区。")?;
    if district == 0 {
        return Ok(group.codes);
    }
    group
        .codes
        .get(district - 1)
        .map(std::slice::from_ref)
        .ok_or_else(|| "请选择有效的区县。".to_string())
}

fn birth_range(
    today: NaiveDate,
    min_age: u32,
    max_age: u32,
) -> Result<(NaiveDate, NaiveDate), String> {
    if min_age > max_age || max_age > MAX_AGE {
        return Err(format!(
            "年龄范围应在 0–{MAX_AGE} 周岁之间，最小年龄不能大于最大年龄。"
        ));
    }

    // Someone born on the anniversary one year before the oldest allowed
    // age has already aged out. The next calendar day starts the range.
    let earliest = today
        .checked_sub_months(Months::new((max_age + 1) * 12))
        .and_then(|bound| bound.succ_opt())
        .filter(|date| date.year() >= 1)
        .ok_or("系统日期过早，请检查 Windows 日期设置。")?;
    let latest = today
        .checked_sub_months(Months::new(min_age * 12))
        .filter(|date| date.year() <= 9999)
        .ok_or("系统日期超出可用范围，请检查 Windows 日期设置。")?;
    Ok((earliest, latest))
}

fn generate_on(
    province: usize,
    district: usize,
    gender: Gender,
    min_age: u32,
    max_age: u32,
    count: usize,
    today: NaiveDate,
) -> Result<String, String> {
    if !(1..=MAX_COUNT).contains(&count) {
        return Err(format!("生成数量请输入 1–{MAX_COUNT} 之间的整数。"));
    }
    let codes = region_codes(province, district)?;
    let (earliest, latest) = birth_range(today, min_age, max_age)?;
    let days = (latest - earliest).num_days() as u64 + 1;
    let (sequence_start, sequence_step, sequence_count) = match gender {
        Gender::Any => (1, 1, 999),
        Gender::Male => (1, 2, 500),
        Gender::Female => (2, 2, 499),
    };
    let per_region = days * sequence_count;
    let space = codes.len() as u64 * per_region;
    if count as u64 > space {
        return Err(format!("当前条件下最多可生成 {space} 条不重复的号码。"));
    }

    let mut rng = rand::rng();
    let mut swaps = HashMap::with_capacity(count);
    let mut output = String::with_capacity(count * 19);

    // Sparse Fisher–Yates shuffle. Even a large candidate space only
    // needs memory proportional to the requested batch size.
    for remaining in (space - count as u64 + 1..=space).rev() {
        let pick = rng.random_range(0..remaining);
        let last = remaining - 1;
        let tail = swaps.remove(&last).unwrap_or(last);
        let index = if pick == last {
            tail
        } else {
            swaps.insert(pick, tail).unwrap_or(pick)
        };

        let code = codes[(index / per_region) as usize];
        let birthday = earliest
            .checked_add_days(Days::new(index % per_region / sequence_count))
            .expect("day index is inside the validated birth range");
        let sequence = sequence_start + (index % sequence_count) * sequence_step;
        if !output.is_empty() {
            output.push('\n');
        }
        let start = output.len();
        write!(
            output,
            "{code:06}{:04}{:02}{:02}{sequence:03}",
            birthday.year(),
            birthday.month(),
            birthday.day()
        )
        .expect("writing to String cannot fail");
        output.push(check_digit(&output.as_bytes()[start..]));
    }
    Ok(output)
}

// GB 11643-1999, §5.1.4: ISO 7064 MOD 11-2.
// https://zjw.beijing.gov.cn/Portals/0/zhuanti/fazhan/%E8%BA%AB%E4%BB%BD%E8%AF%81GB11643-1999.pdf
fn check_digit(digits: &[u8]) -> char {
    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let weighted: u32 = digits
        .iter()
        .zip(WEIGHTS)
        .map(|(&digit, weight)| u32::from(digit - b'0') * weight)
        .sum();
    char::from(b"10X98765432"[(weighted % 11) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn region_snapshot_covers_mainland_provinces() {
        assert_eq!(provinces().len(), 32);
        assert_eq!(districts(0), &["全国随机"]);
        assert_eq!(districts(1)[1], "东城区");
        assert_eq!(ALL_CODES.len(), 2849);
        let unique: HashSet<_> = ALL_CODES.iter().collect();
        assert_eq!(unique.len(), ALL_CODES.len());
        assert!(unique.contains(&441900));
        for (offset, group) in REGION_GROUPS.iter().enumerate() {
            assert_eq!(districts(offset + 1).len(), group.codes.len() + 1);
            assert!(!group.codes.is_empty());
        }
    }

    #[test]
    fn age_range_uses_birthday_boundaries_including_leap_days() {
        assert_eq!(
            birth_range(date(2024, 2, 29), 0, 0).unwrap(),
            (date(2023, 3, 1), date(2024, 2, 29)),
        );
        assert_eq!(
            birth_range(date(2024, 2, 29), 1, 1).unwrap(),
            (date(2022, 3, 1), date(2023, 2, 28)),
        );
        assert_eq!(
            birth_range(date(2025, 2, 28), 4, 4).unwrap(),
            (date(2020, 2, 29), date(2021, 2, 28)),
        );
    }

    #[test]
    fn generates_unique_numbers_matching_the_selected_region_and_gender() {
        let today = date(2026, 11, 18);
        let result = generate_on(1, 1, Gender::Female, 18, 18, 10_000, today).unwrap();
        let mut unique = HashSet::new();
        for sample in result.lines() {
            assert_eq!(sample.len(), 18);
            assert!(unique.insert(sample));
            assert!(sample.starts_with("110101"));
            let birthday = NaiveDate::parse_from_str(&sample[6..14], "%Y%m%d").unwrap();
            assert!((date(2007, 11, 19)..=date(2008, 11, 18)).contains(&birthday));
            let bytes = sample.as_bytes();
            assert_eq!((bytes[16] - b'0') % 2, 0);
            let partial = bytes[..17].iter().fold(0, |current, &byte| {
                (current + u32::from(byte - b'0')) * 2 % 11
            });
            let checksum = if bytes[17] == b'X' {
                10
            } else {
                u32::from(bytes[17] - b'0')
            };
            assert_eq!((partial + checksum) % 11, 1);
        }
        assert_eq!(unique.len(), 10_000);
    }

    #[test]
    fn rejects_invalid_ranges_counts_and_region_indices() {
        let today = date(2026, 11, 18);
        assert!(generate_on(0, 0, Gender::Any, 30, 18, 1, today).is_err());
        assert!(generate_on(0, 0, Gender::Male, 0, 121, 1, today).is_err());
        assert!(generate_on(0, 0, Gender::Female, 0, 120, 0, today).is_err());
        assert!(generate_on(0, 0, Gender::Any, 0, 120, 10_001, today).is_err());
        assert!(generate_on(32, 0, Gender::Any, 18, 30, 1, today).is_err());
        assert!(generate_on(2, usize::MAX, Gender::Any, 18, 30, 1, today).is_err());
    }
}
