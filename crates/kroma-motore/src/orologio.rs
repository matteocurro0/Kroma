//! The time a photo was taken, put right: a camera left on the wrong hour, or on home's time
//! while travelling. The photo's file is never touched: the shift is in its `.kroma`.

use lightcraft_meta::{DateTime, Metadata};

/// Seconds since the first of March of the year 0, in the camera's own time.
#[must_use]
pub fn secondi(t: &DateTime) -> i64 {
    let (anno, mese) = (i64::from(t.year), i64::from(t.month));
    let (a, m) = if mese > 2 {
        (anno, mese - 3)
    } else {
        (anno - 1, mese + 9)
    };
    let giorni = a * 365 + a.div_euclid(4) - a.div_euclid(100)
        + a.div_euclid(400)
        + (153 * m + 2) / 5
        + i64::from(t.day)
        - 1;
    giorni * 86_400 + i64::from(t.hour) * 3600 + i64::from(t.minute) * 60 + i64::from(t.second)
}

/// The date and time of [`secondi`].
#[must_use]
pub fn da_secondi(s: i64) -> DateTime {
    let (giorni, ora) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let era = giorni.div_euclid(146_097);
    let g = giorni.rem_euclid(146_097);
    let a = (g - g / 1460 + g / 36_524 - g / 146_096) / 365;
    let nell_anno = g - (365 * a + a / 4 - a / 100);
    let m = (5 * nell_anno + 2) / 153;
    let mese = if m < 10 { m + 3 } else { m - 9 };
    DateTime {
        year: (a + era * 400 + i64::from(mese <= 2)).clamp(0, 9999) as u16,
        month: mese as u8,
        day: (nell_anno - (153 * m + 2) / 5 + 1) as u8,
        hour: (ora / 3600) as u8,
        minute: (ora / 60 % 60) as u8,
        second: (ora % 60) as u8,
        ..Default::default()
    }
}

/// `t` moved by `di` seconds.
#[must_use]
pub fn sposta(t: DateTime, di: i64) -> DateTime {
    if di == 0 {
        return t;
    }
    DateTime {
        millis: t.millis,
        offset_minutes: t.offset_minutes,
        precision: t.precision,
        ..da_secondi(secondi(&t) + di)
    }
}

/// Moves the capture time in `m` by `di` seconds.
pub fn correggi(m: &mut Metadata, di: i64) {
    m.capture_time = m.capture_time.map(|t| sposta(t, di));
}

/// `2024-07-13 18:20`, or nothing.
#[must_use]
pub fn scritta(s: Option<i64>) -> String {
    s.map_or_else(String::new, |s| {
        let t = da_secondi(s);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.year, t.month, t.day, t.hour, t.minute
        )
    })
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn moving_crosses_days_months_and_leap_years() {
        let t = |iso: &str| DateTime::parse_iso(iso).expect("date");
        for (da, di, a) in [
            ("2024-02-28T23:30:00", 3600, "2024-02-29T00:30:00"),
            ("2023-12-31T23:59:59", 1, "2024-01-01T00:00:00"),
            ("2024-03-01T00:00:00", -86_400, "2024-02-29T00:00:00"),
            ("2026-07-10T10:00:00", -7 * 3600, "2026-07-10T03:00:00"),
        ] {
            let r = sposta(t(da), di);
            assert_eq!(secondi(&r), secondi(&t(a)), "{da}");
            assert_eq!((r.year, r.month, r.day, r.hour), {
                let a = t(a);
                (a.year, a.month, a.day, a.hour)
            });
        }
        for giorno in (0..800_000).step_by(37) {
            assert_eq!(
                secondi(&da_secondi(giorno * 86_400 + 61)),
                giorno * 86_400 + 61
            );
        }
    }
}
