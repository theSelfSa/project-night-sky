//! Where the sun is: NOAA's solar position equations (the ones behind its
//! solar calculator, https://gml.noaa.gov/grad/solcalc/calcdetails.html),
//! good to well under a degree for dates near now. No location permission is
//! needed: latitude and longitude come from settings or the weather's nearest
//! area.

/// The sun seen from a place: altitude above the horizon and azimuth from
/// north, clockwise, both in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub altitude: f64,
    pub azimuth: f64,
    /// The sun's declination (degrees), for checks.
    pub declination: f64,
    /// Equation of time, in minutes (sundial minus clock).
    pub equation_of_time: f64,
}

/// Julian day of a Unix time (seconds).
pub fn julian_day(unix: f64) -> f64 {
    unix / 86_400.0 + 2_440_587.5
}

/// The sun at Unix time `unix` (UTC seconds) from `lat`, `lon` (degrees, east positive).
pub fn sun(unix: f64, lat: f64, lon: f64) -> Sun {
    let jd = julian_day(unix);
    let t = (jd - 2_451_545.0) / 36_525.0;
    let geom_mean_long = (280.46646 + t * (36000.76983 + t * 0.0003032)).rem_euclid(360.0);
    let geom_mean_anom = 357.52911 + t * (35999.05029 - 0.0001537 * t);
    let ecc = 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
    let m = geom_mean_anom.to_radians();
    let eq_ctr = m.sin() * (1.914602 - t * (0.004817 + 0.000014 * t)) + (2.0 * m).sin() * (0.019993 - 0.000101 * t) + (3.0 * m).sin() * 0.000289;
    let true_long = geom_mean_long + eq_ctr;
    let omega = 125.04 - 1934.136 * t;
    let app_long = true_long - 0.00569 - 0.00478 * omega.to_radians().sin();
    let mean_obliq = 23.0 + (26.0 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001813))) / 60.0) / 60.0;
    let obliq = mean_obliq + 0.00256 * omega.to_radians().cos();
    let decl = (obliq.to_radians().sin() * app_long.to_radians().sin()).asin().to_degrees();
    let y = (obliq.to_radians() / 2.0).tan().powi(2);
    let l0 = geom_mean_long.to_radians();
    let eq_time = 4.0
        * (y * (2.0 * l0).sin() - 2.0 * ecc * m.sin() + 4.0 * ecc * y * m.sin() * (2.0 * l0).cos() - 0.5 * y * y * (4.0 * l0).sin() - 1.25 * ecc * ecc * (2.0 * m).sin())
            .to_degrees();
    // Minutes past UTC midnight.
    let minutes = (unix / 60.0).rem_euclid(1440.0);
    let true_solar = (minutes + eq_time + 4.0 * lon).rem_euclid(1440.0);
    let hour_angle = if true_solar / 4.0 < 0.0 { true_solar / 4.0 + 180.0 } else { true_solar / 4.0 - 180.0 };
    let (la, de, ha) = (lat.to_radians(), decl.to_radians(), hour_angle.to_radians());
    let cos_zen = (la.sin() * de.sin() + la.cos() * de.cos() * ha.cos()).clamp(-1.0, 1.0);
    let zenith = cos_zen.acos().to_degrees();
    let altitude = 90.0 - zenith;
    let denom = la.cos() * zenith.to_radians().sin();
    let azimuth = if denom.abs() < 1e-9 {
        if lat > 0.0 { 180.0 } else { 0.0 }
    } else {
        let a = ((la.sin() * zenith.to_radians().cos() - de.sin()) / denom).clamp(-1.0, 1.0).acos().to_degrees();
        if hour_angle > 0.0 { (a + 180.0).rem_euclid(360.0) } else { (540.0 - a).rem_euclid(360.0) }
    };
    Sun { altitude: altitude + refraction(altitude), azimuth, declination: decl, equation_of_time: eq_time }
}

/// Atmospheric refraction (degrees) at an altitude, as NOAA's sheet has it.
fn refraction(alt: f64) -> f64 {
    let te = alt.to_radians().tan();
    let r = if alt > 85.0 {
        0.0
    } else if alt > 5.0 {
        58.1 / te - 0.07 / te.powi(3) + 0.000086 / te.powi(5)
    } else if alt > -0.575 {
        1735.0 + alt * (-518.2 + alt * (103.4 + alt * (-12.79 + alt * 0.711)))
    } else {
        -20.772 / te
    };
    r / 3600.0
}

/// Unix seconds of a UTC calendar date and time (proleptic Gregorian).
#[cfg(test)]
pub fn unix_of(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> f64 {
    // Days from civil (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + hour as i64 * 3600 + minute as i64 * 60) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declination_at_solstices_and_equinoxes() {
        let june = sun(unix_of(2026, 6, 21, 12, 0), 0.0, 0.0);
        assert!((june.declination - 23.44).abs() < 0.1, "{june:?}");
        let december = sun(unix_of(2026, 12, 21, 12, 0), 0.0, 0.0);
        assert!((december.declination + 23.44).abs() < 0.1, "{december:?}");
        let march = sun(unix_of(2026, 3, 20, 12, 0), 0.0, 0.0);
        assert!(march.declination.abs() < 0.5, "{march:?}");
        let september = sun(unix_of(2026, 9, 23, 12, 0), 0.0, 0.0);
        assert!(september.declination.abs() < 0.5, "{september:?}");
    }

    #[test]
    fn the_equation_of_time_peaks() {
        // About +16.4 min early in November, −14.2 in mid February.
        let nov = sun(unix_of(2026, 11, 3, 12, 0), 0.0, 0.0);
        assert!((nov.equation_of_time - 16.4).abs() < 0.3, "{nov:?}");
        let feb = sun(unix_of(2026, 2, 11, 12, 0), 0.0, 0.0);
        assert!((feb.equation_of_time + 14.2).abs() < 0.3, "{feb:?}");
    }

    #[test]
    fn noon_altitude_and_azimuth() {
        // At local solar noon the sun is due south (north of the tropics), at
        // 90 − (latitude − declination).
        for (lat, lon) in [(51.5, -0.13), (40.0, -105.0), (18.5, 73.9), (-33.9, 151.2)] {
            let day = unix_of(2026, 6, 21, 0, 0);
            // Find solar noon by the highest altitude, minute by minute.
            let (mut best, mut at) = (-90.0, 0.0);
            for m in 0..1440 {
                let s = sun(day + m as f64 * 60.0, lat, lon);
                if s.altitude > best {
                    best = s.altitude;
                    at = day + m as f64 * 60.0;
                }
            }
            let s = sun(at, lat, lon);
            let expect = 90.0 - (lat - s.declination).abs();
            assert!((s.altitude - expect).abs() < 0.5, "lat {lat}: {} vs {expect}", s.altitude);
            if lat > s.declination {
                assert!((s.azimuth - 180.0).abs() < 2.0, "lat {lat}: az {}", s.azimuth);
            } else {
                assert!(s.azimuth < 2.0 || s.azimuth > 358.0, "lat {lat}: az {}", s.azimuth);
            }
        }
    }

    #[test]
    fn mornings_are_east_and_nights_below() {
        // London, 21 June: 06:00 UTC the sun is up in the east-northeast;
        // 23:00 UTC it's below the horizon.
        let morning = sun(unix_of(2026, 6, 21, 6, 0), 51.5, -0.13);
        assert!(morning.altitude > 10.0 && morning.azimuth > 50.0 && morning.azimuth < 110.0, "{morning:?}");
        let night = sun(unix_of(2026, 6, 21, 23, 0), 51.5, -0.13);
        assert!(night.altitude < 0.0, "{night:?}");
    }

    #[test]
    fn calendar_dates_become_unix_time() {
        assert_eq!(unix_of(1970, 1, 1, 0, 0), 0.0);
        assert_eq!(unix_of(2000, 3, 1, 0, 0), 951_868_800.0);
        assert_eq!(unix_of(2026, 12, 11, 12, 30), 1_796_992_200.0);
    }
}
