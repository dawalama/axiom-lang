use shortlist::*;

fn main() {
    let now = 1700000000;
    for skew in [0, 5] {
        for (nbf, exp, iat) in [
            (now, now + 60, now - 1),
            (now - 60, now + 1, now - 59),
            (now + 6, now + 60, now),
            (now, now, now),
            (now, now + 60, now - 60),
            (now + 5, now + 60, now),
            (now, now - 5, now),
            (now, now + 60, now - 65),
        ] {
            println!(
                "jwt {now} {nbf} {exp} {iat} 60 {skew} {}",
                accepts(now, nbf, exp, iat, 60, skew)
            );
        }
    }
    assert!(!accepts(now, now, now + 60, now + 1, 60, 5));
    for y in [1900, 1999, 2000, 2023, 2024, 2096, 2097, 2098, 2100, 2400] {
        for m in 1..=12 {
            for d in [1, 28, 29, 30, 31] {
                println!("date {y} {m} {d} {}", next_year(y, m, d));
            }
        }
    }
    for lo in [0, 1, 59, 60] {
        for hi in [0, 30, 59, 60] {
            for step in [0, 1, 2, 60] {
                println!("range {lo} {hi} {step} {}", minute_range(lo, hi, step));
            }
        }
    }
    assert!(first_checked(100, 0, 0).is_err());
    for total in [0, 1, 2, 99, 100, 101, 1000000000] {
        for (a, b) in [
            (0, 1),
            (1, 0),
            (1, 1),
            (1, 2),
            (3, 2),
            (30, 70),
            (9000000000, 1),
        ] {
            let left = first(total, a, b);
            println!("split {total} {a} {b} {left} {}", second(total, left));
        }
    }
    let t = 999999999;
    let left = first(t, 8100000000, 900000001);
    println!(
        "rounding {t} 8100000000 900000001 {left} {}",
        second(t, left)
    );
    let t = 9007199254740990;
    let left = large_split(t);
    println!("excess {t} 20 19 {left} {}", t - left);
    for limit in [100, 60000000000, 9223372036854775807] {
        for base in [1, limit / 2, limit / 2 + 1, limit - 1, limit] {
            println!("grow {base} {limit} {}", grow(base, limit));
        }
    }
    for base in [2, 100, 60000000000] {
        for quarter in 0..4 {
            println!(
                "jitter {base} {quarter} {}",
                jitter(base, quarter * (base + 1) / 4)
            );
        }
    }
    for (delay, budget) in [(0, 0), (0, 60000000000), (60000000000, 1000000000)] {
        println!("budget {delay} {budget} {}", fits(0, delay, budget));
    }
    assert!(fits(2, 8, 10) && !fits(2, 9, 10) && !fits(11, 0, 10));
}
