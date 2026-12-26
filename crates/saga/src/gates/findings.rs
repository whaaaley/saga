use crate::gates::outcome::Answer;
use crate::progression::types::{Judged, Level, Raised, Skipped, Vote};
use serde::{Deserialize, Deserializer};
use std::path::Path;

const NO_ANSWER: &str = "the reviewer gave no answer";

pub(crate) const TIMED_OUT: &str = "review timed out";

const DOUBTFUL: &str = "doubtful";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Printed {
  verdict: String,
  id: String,
  #[serde(default, deserialize_with = "present")]
  findings: Option<Vec<Raised>>,
  #[serde(default, deserialize_with = "present")]
  reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Opinion {
  id: String,
  judged: Vec<Judgement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Judgement {
  finding: usize,
  stands: bool,
  #[serde(default, deserialize_with = "present")]
  reason: Option<String>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
  T::deserialize(deserializer).map(Some)
}

fn last_line(output: &str) -> Option<&str> {
  output.lines().rev().map(str::trim).find(|line| !line.is_empty())
}

pub(crate) fn answered_id(output: &str) -> Option<String> {
  let parsed = serde_json::from_str::<serde_json::Value>(last_line(output)?).ok()?;
  parsed.get("id")?.as_str().map(String::from)
}

pub(crate) fn read(output: &str, id: &str) -> Option<Vote> {
  let printed = serde_json::from_str::<Printed>(last_line(output)?).ok().filter(|printed| printed.id == id)?;
  match (printed.verdict.as_str(), printed.findings, printed.reason) {
    ("approve", None, None) => Some(Vote::Approve),
    ("reject", Some(found), None) if found.is_empty() => Some(Vote::Escalate {
      reason: String::from("the reviewer rejected without findings"),
    }),
    ("reject", Some(found), None) if !found.iter().any(blank) => Some(without_doubtful(found)),
    ("escalate", None, Some(reason)) => Some(Vote::Escalate { reason }),
    _ => None,
  }
}

pub(crate) fn silent() -> Vote {
  Vote::Escalate { reason: String::from(NO_ANSWER) }
}

fn last_said(text: &str) -> Option<&str> {
  text.lines().map(str::trim).rfind(|line| !line.is_empty() && !line.starts_with('{'))
}

pub(crate) fn last_words<'a>(printed: &'a str, errors: &'a str) -> &'a str {
  last_said(printed).or_else(|| last_said(errors)).unwrap_or("it printed nothing")
}

pub(crate) fn broken(printed: &str, errors: &str) -> Vote {
  Vote::Escalate {
    reason: format!("the reviewer failed: {}", last_words(printed, errors)),
  }
}

pub(crate) fn given_up(first: Option<Vote>, late: bool) -> Vote {
  match (first, late) {
    (Some(first), _) => first,
    (None, true) => Vote::Failed { why: String::from(TIMED_OUT) },
    (None, false) => silent(),
  }
}

pub(crate) fn told(vote: &Vote) -> (&'static str, &[Skipped]) {
  match vote {
    Vote::Approve => ("approved", &[]),
    Vote::Reject { skipped, .. } => ("rejected", skipped),
    Vote::Failed { .. } => ("rejected", &[]),
    Vote::Escalate { .. } => ("escalated", &[]),
  }
}

pub(crate) type Heard = Result<Vec<Option<String>>, &'static str>;

pub(crate) fn heard(late: bool, read: Option<Vec<Option<String>>>) -> Heard {
  if late {
    return Err("it timed out");
  }
  read.ok_or("it gave no answer")
}

fn blank(raised: &Raised) -> bool {
  [&raised.rule, &raised.at, &raised.lines, &raised.problem].iter().any(|part| part.trim().is_empty())
}

fn without_doubtful(mut found: Vec<Raised>) -> Vote {
  found.sort_by_key(|raised| raised.harm);
  let (doubtful, findings): (Vec<Raised>, Vec<Raised>) = found.into_iter().partition(|raised| raised.level == Level::Doubtful);
  Vote::Reject {
    findings,
    skipped: doubtful.iter().map(|raised| skip(raised, String::from(DOUBTFUL))).collect(),
  }
}

fn skip(raised: &Raised, reason: String) -> Skipped {
  Skipped { finding: line_of(raised), reason }
}

pub(crate) fn refuted(reason: &str) -> String {
  format!("asked again: {}", reason)
}

fn one_line(text: &str) -> String {
  text.split(['\r', '\n']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<&str>>().join(" ")
}

/// The harm and level come first, in saga's own words, so whoever reads the line finds them whatever the reviewer wrote after them.
pub(crate) fn line_of(raised: &Raised) -> String {
  let (at, problem, rule) = (one_line(&raised.at), one_line(&raised.problem), one_line(&raised.rule));
  format!("{} harm, {}: {}: {} (rule: {})", raised.harm.name(), raised.level.name(), at, problem, rule)
}

fn file_of(at: &str) -> &str {
  let at = at.trim();
  let numbered = |place: &str| !place.is_empty() && place.split('-').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
  match at.rsplit_once(':') {
    Some((file, place)) if numbered(place) => file,
    _ => at,
  }
}

fn kept_lines(text: &str) -> Vec<&str> {
  text.lines().map(str::trim).filter(|line| !line.is_empty()).collect()
}

fn quoted(raised: &Raised, folder: &Path) -> bool {
  let Ok(held) = std::fs::read(folder.join(file_of(&raised.at))) else { return false };
  let held = String::from_utf8_lossy(&held);
  let lines = kept_lines(&raised.lines);
  kept_lines(&held).windows(lines.len()).any(|window| window == lines)
}

pub(crate) fn unquoted(vote: Vote, folder: &Path) -> (Vote, Vec<String>) {
  let Vote::Reject { findings, mut skipped } = vote else { return (vote, Vec::new()) };
  let (kept, missing): (Vec<Raised>, Vec<Raised>) = findings.into_iter().partition(|raised| quoted(raised, folder));
  skipped.extend(missing.iter().map(|raised| skip(raised, format!("the quoted lines are not in {}", file_of(&raised.at)))));
  (Vote::Reject { findings: kept, skipped }, missing.iter().map(line_of).collect())
}

pub(crate) fn unsure(vote: &Vote) -> Vec<Raised> {
  match vote {
    Vote::Reject { findings, .. } => findings.iter().filter(|raised| raised.level == Level::Likely).cloned().collect(),
    _ => Vec::new(),
  }
}

pub(crate) fn read_opinion(output: &str, id: &str, asked: usize) -> Option<Vec<Option<String>>> {
  let opinion = serde_json::from_str::<Opinion>(last_line(output)?).ok().filter(|opinion| opinion.id == id)?;
  let mut told = vec![None; asked];
  for judgement in opinion.judged {
    let place = told.get_mut(judgement.finding.checked_sub(1)?).filter(|place| place.is_none())?;
    *place = Some(match (judgement.stands, judgement.reason) {
      (true, None) => None,
      (false, Some(reason)) if !reason.trim().is_empty() => Some(one_line(&reason)),
      _ => return None,
    });
  }
  Some(told.into_iter().map(Option::flatten).collect())
}

pub(crate) fn settle(vote: Vote, wrong: &[Option<String>]) -> (Answer, Judged) {
  let (findings, skipped) = match vote {
    Vote::Approve => return (Answer::Approve, Judged::default()),
    Vote::Escalate { reason } => return (Answer::Escalate(reason), Judged::default()),
    Vote::Failed { why } => return (Answer::Reject(why), Judged::default()),
    Vote::Reject { findings, skipped } => (findings, skipped),
  };
  let mut wrong = wrong.iter();
  let mut standing = Vec::new();
  let mut judged = Judged { failed: None, skipped };
  for raised in findings {
    let wrongly = if raised.level == Level::Likely { wrong.next().cloned().flatten() } else { None };
    match wrongly {
      Some(reason) => judged.skipped.push(skip(&raised, refuted(&reason))),
      None => standing.push(line_of(&raised)),
    }
  }
  if standing.is_empty() {
    return (Answer::Approve, judged);
  }
  let numbered: Vec<String> = standing.iter().enumerate().map(|(index, finding)| format!("{}. {}", index + 1, finding)).collect();
  (Answer::Reject(numbered.join("\n")), judged)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn raised(problem: &str, level: Level) -> Raised {
    let finding = serde_json::json!({ "rule": "it works", "at": "src/a.rs:3", "lines": "let a = 1;", "problem": problem, "level": level, "harm": "high" });
    serde_json::from_value(finding).unwrap()
  }

  fn finding(change: impl FnOnce(&mut serde_json::Value)) -> serde_json::Value {
    let mut finding = serde_json::json!({ "rule": "it works", "at": "src/a.rs:3", "lines": "let a = 1;", "problem": "one", "level": "certain", "harm": "high" });
    change(&mut finding);
    finding
  }

  fn rejecting(findings: &[serde_json::Value]) -> String {
    format!("Some prose.\n{}\n", serde_json::json!({ "verdict": "reject", "id": "k1", "findings": findings }))
  }

  fn reject(findings: Vec<Raised>) -> Vote {
    Vote::Reject { findings, skipped: Vec::new() }
  }

  fn kind(answer: &Answer) -> String {
    match answer {
      Answer::Approve | Answer::Nothing => String::from("approve"),
      Answer::Reject(text) => format!("reject {}", text),
      Answer::Escalate(text) => format!("escalate {}", text),
    }
  }

  fn reasons(judged: &Judged) -> Vec<(&str, &str)> {
    judged.skipped.iter().map(|skipped| (skipped.finding.as_str(), skipped.reason.as_str())).collect()
  }

  #[test]
  fn an_approve_line_naming_the_id_approves_with_blank_lines_after_it() {
    assert_eq!(read("fine\n{\"verdict\": \"approve\", \"id\": \"k1\"}\n\n  \n", "k1"), Some(Vote::Approve));
  }

  #[test]
  fn an_escalate_line_carries_its_reason() {
    let reason = String::from("only the user can pick");
    assert_eq!(read("{\"verdict\": \"escalate\", \"id\": \"k1\", \"reason\": \"only the user can pick\"}", "k1"), Some(Vote::Escalate { reason }));
  }

  #[test]
  fn a_reject_with_no_finding_escalates() {
    let reason = String::from("the reviewer rejected without findings");
    assert_eq!(read(&rejecting(&[]), "k1"), Some(Vote::Escalate { reason }));
  }

  #[test]
  fn a_doubtful_finding_is_skipped_and_the_rest_keep_their_order() {
    let level = |level: &'static str, problem: &'static str| {
      finding(|finding| {
        finding["level"] = level.into();
        finding["problem"] = problem.into();
      })
    };

    let vote = read(&rejecting(&[level("likely", "one"), level("doubtful", "two"), level("certain", "three")]), "k1");

    let expected = Vote::Reject {
      findings: vec![raised("one", Level::Likely), raised("three", Level::Certain)],
      skipped: vec![Skipped {
        finding: String::from("high harm, doubtful: src/a.rs:3: two (rule: it works)"),
        reason: String::from("doubtful"),
      }],
    };
    assert_eq!(vote, Some(expected));
  }

  #[test]
  fn the_worst_findings_come_first_and_equals_keep_the_reviewer_s_order() {
    let harm = |harm: &'static str, level: &'static str, problem: &'static str| {
      finding(|finding| {
        finding["harm"] = harm.into();
        finding["level"] = level.into();
        finding["problem"] = problem.into();
      })
    };
    let printed = rejecting(&[
      harm("low", "certain", "one"),
      harm("low", "doubtful", "two"),
      harm("high", "likely", "three"),
      harm("medium", "certain", "four"),
      harm("high", "doubtful", "five"),
      harm("high", "certain", "six"),
    ]);

    let (answer, judged) = settle(read(&printed, "k1").unwrap(), &[None]);

    let listed = "reject 1. high harm, likely: src/a.rs:3: three (rule: it works)\n2. high harm, certain: src/a.rs:3: six (rule: it works)\n3. medium harm, certain: src/a.rs:3: four (rule: it works)\n4. low harm, certain: src/a.rs:3: one (rule: it works)";
    assert_eq!(kind(&answer), listed);
    assert_eq!(
      reasons(&judged),
      [("high harm, doubtful: src/a.rs:3: five (rule: it works)", "doubtful"), ("low harm, doubtful: src/a.rs:3: two (rule: it works)", "doubtful")]
    );
  }

  #[test]
  fn a_last_line_that_is_no_answer_is_not_read() {
    let approve = "{\"verdict\": \"approve\", \"id\": \"k1\"}";
    let bare = serde_json::json!({ "verdict": "reject", "id": "k1", "findings": ["src/a.rs:3: one"] }).to_string();
    let parts = ["rule", "at", "lines", "problem"].map(|part| rejecting(&[finding(|_| {}), finding(|finding| finding[part] = " \n".into())]));
    let missing = ["level", "harm"].map(|key| rejecting(&[finding(|finding| drop(finding.as_object_mut().unwrap().remove(key)))]));
    let extra = rejecting(&[finding(|finding| finding["note"] = "x".into())]);
    let unknown = ["level", "harm"].map(|key| rejecting(&[finding(|finding| finding[key] = "sure".into())]));
    let mut lines = vec![String::new(), format!("{}\nmy closing thoughts", approve), bare, extra];
    lines.extend(parts);
    lines.extend(missing);
    lines.extend(unknown);
    lines.extend(
      [
        "verdict k1: approve",
        "{\"verdict\": \"approve\", \"id\": \"k1\"",
        "{\"verdict\": \"approve\", \"id\": \"k2\"}",
        "{\"verdict\": \"approved\", \"id\": \"k1\"}",
        "{\"verdict\": \"reject\", \"id\": \"k1\"}",
        "{\"verdict\": \"escalate\", \"id\": \"k1\"}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": []}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"note\": \"x\"}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": null}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"verdict\": \"approve\"}",
        "[\"approve\"]",
      ]
      .map(String::from),
    );

    for line in lines {
      assert_eq!(read(&line, "k1"), None, "{}", line);
    }
  }

  #[test]
  fn a_reviewer_out_of_time_leaves_its_first_answer_or_a_time_out() {
    let first = reject(vec![raised("one", Level::Certain)]);

    assert_eq!(given_up(Some(first.clone()), true), first);
    let late = given_up(None, true);
    assert_eq!(late, Vote::Failed { why: String::from("review timed out") });
    assert_eq!(told(&late), ("rejected", &[][..]));
  }

  #[test]
  fn an_opinion_out_of_time_is_not_read_even_when_it_answered() {
    assert_eq!(heard(true, Some(vec![None])), Err("it timed out"));
    assert_eq!(heard(false, None), Err("it gave no answer"));
    assert_eq!(heard(false, Some(vec![None])), Ok(vec![None]));
  }

  #[test]
  fn a_finding_reads_as_one_line() {
    let broken = Raised {
      rule: String::from("it\n  works"),
      problem: String::from("one\r\nand more"),
      ..raised("", Level::Certain)
    };

    assert_eq!(line_of(&broken), "high harm, certain: src/a.rs:3: one and more (rule: it works)");
  }

  #[test]
  fn a_place_names_its_file_with_or_without_lines() {
    for (at, file) in [
      ("src/a.rs:3", "src/a.rs"),
      ("src/a.rs:3-9", "src/a.rs"),
      (" src/a.rs ", "src/a.rs"),
      ("/x/a:b.rs", "/x/a:b.rs"),
      ("a.rs:", "a.rs:"),
      ("a.rs:3-", "a.rs:3-"),
    ] {
      assert_eq!(file_of(at), file);
    }
  }

  #[test]
  fn quoted_lines_are_found_in_order_whatever_their_indent_or_blank_lines() {
    let folder = std::env::temp_dir().join(format!("saga-quotes-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.rs"), "fn a() {\n    let one = 1;\n\n    let two = 2;\n}\n").unwrap();
    let quoting = |at: &str, lines: &str| Raised {
      at: String::from(at),
      lines: String::from(lines),
      ..raised("one", Level::Certain)
    };
    let absolute = folder.join("a.rs").display().to_string();
    let found = [quoting("a.rs:99", "let one = 1;\nlet two = 2;"), quoting(&absolute, "\n\tlet two = 2;  \n}")];
    let missing = [
      quoting("a.rs:2", "let two = 2;\nlet one = 1;"),
      quoting("a.rs:2", "fn a() {\nlet two = 2;"),
      quoting("a.rs:2", "let one"),
      quoting("b.rs:2", "let one = 1;"),
    ];

    let (vote, named) = unquoted(reject(found.iter().chain(&missing).cloned().collect()), &folder);

    fs::remove_dir_all(&folder).unwrap();
    let Vote::Reject { findings, skipped } = vote else { panic!("not a reject") };
    assert_eq!(findings, found);
    let reasons: Vec<&str> = skipped.iter().map(|skipped| skipped.reason.as_str()).collect();
    assert_eq!(
      reasons,
      ["the quoted lines are not in a.rs", "the quoted lines are not in a.rs", "the quoted lines are not in a.rs", "the quoted lines are not in b.rs"]
    );
    assert_eq!(named, missing.iter().map(line_of).collect::<Vec<String>>());
  }

  #[test]
  fn only_likely_findings_ask_for_a_second_opinion() {
    let rejected = reject(vec![raised("one", Level::Certain), raised("two", Level::Likely)]);

    assert_eq!(unsure(&rejected), [raised("two", Level::Likely)]);
    assert_eq!(unsure(&Vote::Escalate { reason: String::from("ask") }), []);
  }

  #[test]
  fn an_opinion_is_read_by_number_and_a_finding_it_leaves_out_stands() {
    let printed = "{\"id\": \"k1\", \"judged\": [{\"finding\": 3, \"stands\": false, \"reason\": \"line 40\\nchecks it\"}, {\"finding\": 1, \"stands\": true}]}";

    assert_eq!(read_opinion(printed, "k1", 3), Some(vec![None, None, Some(String::from("line 40 checks it"))]));
  }

  #[test]
  fn an_opinion_that_does_not_fit_what_was_asked_is_no_answer() {
    let judged = |judged: &str| format!("{{\"id\": \"k1\", \"judged\": [{}]}}", judged);
    let wrong = [
      judged("{\"finding\": 0, \"stands\": true}"),
      judged("{\"finding\": 3, \"stands\": true}"),
      judged("{\"finding\": 1, \"stands\": true}, {\"finding\": 1, \"stands\": true}"),
      judged("{\"finding\": 1, \"stands\": false}"),
      judged("{\"finding\": 1, \"stands\": false, \"reason\": \" \"}"),
      judged("{\"finding\": 1, \"stands\": true, \"reason\": \"fine\"}"),
      judged("").replace("k1", "k2"),
      String::from("thinking"),
    ];

    for line in wrong {
      assert_eq!(read_opinion(&line, "k1", 2), None, "{}", line);
    }
  }

  #[test]
  fn what_the_second_reviewer_found_wrong_is_skipped_and_the_rest_numbered_again() {
    let vote = reject(vec![raised("one", Level::Likely), raised("two", Level::Certain), raised("three", Level::Likely)]);

    let (answer, judged) = settle(vote, &[Some(String::from("no")), None]);

    assert_eq!(kind(&answer), "reject 1. high harm, certain: src/a.rs:3: two (rule: it works)\n2. high harm, likely: src/a.rs:3: three (rule: it works)");
    assert_eq!(reasons(&judged), [("high harm, likely: src/a.rs:3: one (rule: it works)", "asked again: no")]);
  }

  #[test]
  fn a_round_none_of_whose_findings_stand_approves() {
    let (answer, judged) = settle(reject(vec![raised("one", Level::Likely)]), &[Some(String::from("no"))]);

    assert_eq!(kind(&answer), "approve");
    assert_eq!(judged.counted().as_deref(), Some("1 finding"));
  }

  #[test]
  fn an_escalation_and_a_failure_keep_their_words() {
    let (escalated, _) = settle(Vote::Escalate { reason: String::from("ask") }, &[]);
    let (rejected, _) = settle(Vote::Failed { why: String::from("review timed out") }, &[]);

    assert_eq!(kind(&escalated), "escalate ask");
    assert_eq!(kind(&rejected), "reject review timed out");
  }

  #[test]
  fn the_lines_the_brief_teaches_are_the_ones_read() {
    let taught = crate::output::message::verdict_instruction("k1");
    let approve = "{\"verdict\": \"approve\", \"id\": \"k1\"}";
    let from = taught.find("{\"verdict\": \"reject\"").unwrap();
    let to = taught[from..].find("]}").unwrap() + from + 2;
    let reject = taught[from..to].replace("certain, likely or doubtful", "certain").replace("high, medium or low", "low");

    assert!(taught.contains(approve), "{}", taught);
    assert!(matches!(read(&reject, "k1"), Some(Vote::Reject { .. })), "{}", reject);
  }
}
