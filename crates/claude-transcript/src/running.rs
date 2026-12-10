//! The words for what a session has running: its cron jobs' schedules. Shared by the phone app
//! and the terminal client.

use claude_hub::protocol::CronJob;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// A job's schedule in words: Claude Code's `human` text with its first letter lowered, or, where
/// that is only the expression again, words for a fixed time, weekdays or a day of the month, or
/// else the expression as it is.
pub fn cron_words(job: &CronJob) -> String {
    let human = job.human.trim();
    let cron = job.cron.trim();
    if human.is_empty() || human == cron {
        let expression = if cron.is_empty() { human } else { cron };
        return words_of_expression(expression).unwrap_or_else(|| expression.to_string());
    }
    let mut chars = human.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn number(field: &str, min: u32, max: u32) -> Option<u32> {
    field
        .parse::<u32>()
        .ok()
        .filter(|n| (min..=max).contains(n))
}

/// The weekdays a field names (`1-5`, `1,3`, `0`), Sunday as 0.
fn weekdays(field: &str) -> Option<Vec<u32>> {
    let mut days = Vec::new();
    for part in field.split(',') {
        match part.split_once('-') {
            Some((from, to)) => {
                let (from, to) = (number(from, 0, 7)?, number(to, 0, 7)?);
                if from > to {
                    return None;
                }
                days.extend(from..=to);
            }
            None => days.push(number(part, 0, 7)?),
        }
    }
    for day in &mut days {
        *day %= 7;
    }
    days.sort_unstable();
    days.dedup();
    Some(days)
}

fn words_of_expression(expression: &str) -> Option<String> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, dom, month, dow] = fields[..] else {
        return None;
    };
    let at = format!("{:02}:{:02}", number(hour, 0, 23)?, number(minute, 0, 59)?);
    match (dom, month, dow) {
        ("*", "*", "*") => Some(format!("daily at {at}")),
        ("*", "*", dow) => {
            let days = weekdays(dow)?;
            let text = if days == [1, 2, 3, 4, 5] {
                "weekdays".to_string()
            } else if days == [0, 6] {
                "weekends".to_string()
            } else {
                days.iter()
                    .map(|d| DAYS[*d as usize])
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            Some(format!("{text} at {at}"))
        }
        (dom, "*", "*") => Some(format!("day {} of the month at {at}", number(dom, 1, 31)?)),
        (dom, month, "*") => Some(format!(
            "{} {} at {at}",
            number(dom, 1, 31)?,
            MONTHS[number(month, 1, 12)? as usize - 1]
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(cron: &str, human: &str) -> CronJob {
        CronJob {
            id: "c1".into(),
            cron: cron.into(),
            human: human.into(),
            prompt: String::new(),
            recurring: true,
            next_ms: None,
        }
    }

    #[test]
    fn claude_codes_words_come_first_letter_lowered() {
        assert_eq!(
            cron_words(&job("*/2 * * * *", "Every 2 minutes")),
            "every 2 minutes"
        );
    }

    #[test]
    fn a_bare_expression_gets_words_where_there_are_some() {
        let words = |cron: &str| cron_words(&job(cron, cron));
        assert_eq!(words("31 01 10 12 *"), "10 Dec at 01:31");
        assert_eq!(words("0 9 * * 1-5"), "weekdays at 09:00");
        assert_eq!(words("30 14 * * 1,3"), "Mon, Wed at 14:30");
        assert_eq!(words("0 9 1 * *"), "day 1 of the month at 09:00");
        assert_eq!(words("0 9 * * *"), "daily at 09:00");
        assert_eq!(words("0 9 * * 0,6"), "weekends at 09:00");
        assert_eq!(words("0 9 * * 7"), "Sun at 09:00");
    }

    #[test]
    fn anything_else_stays_the_expression() {
        let words = |cron: &str| cron_words(&job(cron, cron));
        assert_eq!(words("*/5 * * * *"), "*/5 * * * *");
        assert_eq!(words("0 9 * 3 *"), "0 9 * 3 *");
        assert_eq!(words("0 9 32 * *"), "0 9 32 * *");
        assert_eq!(words("0 9 * * 5-1"), "0 9 * * 5-1");
        assert_eq!(words("0 9 * *"), "0 9 * *");
        assert_eq!(words("not a cron"), "not a cron");
    }

    #[test]
    fn a_job_without_human_text_uses_its_expression() {
        assert_eq!(cron_words(&job("0 9 * * *", "")), "daily at 09:00");
        assert_eq!(cron_words(&job("", "")), "");
    }
}
