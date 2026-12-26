use crate::parse;
use crate::parse::{Current, Run, Status, View};
use crate::tabs::Lifecycle;
use std::sync::Arc;

pub(super) struct Saga {
  pub(super) status: Arc<Status>,
  pub(super) current: Option<Current>,
  pub(super) state: Lifecycle,
}

fn printed(code: i32, stdout: &str) -> Run {
  Run::Exited {
    code,
    stdout: String::from(stdout),
    stderr: String::new(),
  }
}

fn spent(status: &str) -> String {
  let worked = |line: &&str| {
    let step = line.split(' ').next().unwrap_or_default();
    ["passed ", "active "].iter().any(|label| status.contains(&format!("  {} {}. ", label, step)))
  };
  TOKENS.lines().filter(worked).map(|line| format!("{}\n", line)).collect()
}

pub(super) fn saga(code: i32, status: &str, current: &str) -> Saga {
  saga_marked(code, status, current, MARKS)
}

pub(super) fn saga_marked(code: i32, status: &str, current: &str, marks: &str) -> Saga {
  let view = parse::with_tokens(parse::view(printed(code, status), printed(0, current), printed(0, marks)), printed(0, &spent(status)));
  let View::Saga { status, current, state } = view else { panic!("the sample status is no saga's") };
  Saga {
    status,
    current: current.map(|current| *current),
    state,
  }
}

const MARKS: &str = "\
1 user_review
2 file_updated
3 agent_review
4 agent_build
5 command_succeed
6 agent_review
7 command_succeed
8 command_succeed
9 user_review
10 command_succeed
";

const TOKENS: &str = "\
3 1 reviewer 48210 912400 gemini-4-carbon-medium
3 1 second-opinion 9120 104300 claude-sonnet-5-6
3 2 reviewer 0 0 unknown
6 1 reviewer 90197 1403377 gemini-4-carbon-medium
6 2 reviewer 31650 2210048 claude-fable-5-2
";

pub(super) const RUNNING: &str = "\
CSV export
milestone 1: Export from the command line
chapter 1 / design blue: Settle the export's contract
    began 1797738023289
  passed  1. Show the user the design
  passed  2. Write the export command into README.md as the contract
  passed  3. Review README.md with the reviewer agent (2 rounds)
    round 1
      answered 1. medium harm, certain: README.md:214: The contract never says which column order the file uses. (rule: the contract names every choice)
    round 2
chapter 2 / feature green: Write the rows
    began 1797741740736
  passed  4. Write tests for the export as README.md states it
  passed  5. Make every test compile
  active  6. Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean (round 3)
    round 1
      answered 1. medium harm, certain: tests/export.rs:41: The test passes when the header row is missing. (rule: the header row is written)
      answered 2. low harm, certain: tests/export.rs:58: The fixture could use a builder. (rule: tests share one fixture)
      skipped  1. low harm, doubtful: tests/export.rs:12: The name is long. (rule: names are short): doubtful
      skipped  2. medium harm, likely: tests/export.rs:30: The case asserts nothing. (rule: every row is written): asked again: line 61 compares the file
    round 2
      open     1. high harm, likely: tests/export.rs:77: No test covers a value holding a comma and a quote. (rule: every value reads back)
      open     2. medium harm, certain: tests/export.rs:96: The empty table case asserts nothing. (rule: every row is written)
  locked  7. Implement the export until every test passes
milestone 2: Export from the window
chapter 3 / feature green: Add the export button
    needs 2
  locked  8. Draw the button beside the table's title
  locked  9. Show the user the running window
  locked  10. Commit the work
";

pub(super) const RUNNING_CURRENT: &str = "\
CSV export: stopped at step 6 of 10, for the agent, round 3
stop: review rejected
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
finding: 1. high harm, likely: tests/export.rs:77: No test covers a value holding a comma and a quote. (rule: every value reads back)
finding: 2. medium harm, certain: tests/export.rs:96: The empty table case asserts nothing. (rule: every row is written)
next: fix each finding, then run saga go
";

pub(super) const LONG_REVIEW_CURRENT: &str = "\
CSV export: stopped at step 6 of 10, for the agent, round 3
stop: review rejected
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
finding: 1. medium harm, certain: src/export.rs:41: A value holding a comma, a quote and a line break at once is quoted only for the comma, so the quote inside it ends the field early and every later column of that row moves one place to the right when a spreadsheet opens the file. (rule: every value reads back)
finding: 2. medium harm, certain: src/export.rs:58: The header row is written before the filter runs, so a table with no matching row still exports a header alone, while the contract says an empty result writes no file. (rule: an empty result writes no file)
finding: 3. high harm, likely: tests/export.rs:77: No test covers a value holding a comma and a quote. (rule: every value reads back)
finding: 4. medium harm, certain: tests/export.rs:96: The empty table case asserts nothing: it calls the export and drops the result, so it passes whether the file is empty, missing or holds the rows of the case before it. (rule: every row is written)
finding: 5. medium harm, certain: src/export/writers/spreadsheet/quoting/line_breaks_inside_quoted_values.rs:1204: The path above is long on purpose, and so is /home/you/projects/csv-export/target/release/build/export-5f2c9d1e7a3b4860/out/generated_quoting_table.rs, which has no space to wrap at. (rule: the export reads back as written)
finding: 6. medium harm, certain: src/cli.rs:112: --output accepts a folder and then fails with a bare operating system error instead of naming the argument. (rule: the export reads back as written)
finding: 7. medium harm, certain: src/cli.rs:130: The exit status is 0 when the disk fills part way through, so a script cannot tell a cut-off export from a whole one. (rule: the export reads back as written)
finding: 8. medium harm, certain: docs/export.md:18: The example shows a semicolon between values, but the export writes commas. (rule: the export reads back as written)
next: fix each finding, then run saga go
";

pub(super) const REVIEWING_CURRENT: &str = "\
CSV export: running step 6 of 10, round 3
running: review
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
next: stop
";

pub(super) const PAUSED_CURRENT: &str = "\
CSV export: paused at step 6 of 10, round 3
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
next: tell the user the saga is paused, then stop
";

pub(super) const HELD_CURRENT: &str = "\
CSV export: stopped by the user at step 6 of 10, round 3
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
hint: only the user lets it go on, in the window; saga go starts nothing until then
next: stop, and wait for the user
";

pub(super) const STUCK_CURRENT: &str = "\
CSV export: stopped at step 6 of 10, for the agent, round 3
stop: stuck: the contract names two column orders, and only the user can choose
prompt: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
check: agent review
next: tell the user why it is stuck, then stop; run saga go once you have their answer
";

pub(super) const ASKED: &str = "\
CSV export
chapter 1 / design blue: Settle the export's contract
    began 1797738023289
  active  1. Show the user the design
    stop     sign-off: Show the user the design
    asks     sign-off 91b7
  locked  2. Write the export command into README.md as the contract
  locked  3. Review README.md with the reviewer agent
chapter 2 / feature green: Write the rows
    needs 1
  locked  4. Write tests for the export as README.md states it
";

pub(super) const ASKED_CURRENT: &str = "\
CSV export: stopped at step 1 of 10, for the user
stop: sign-off: Show the user the design
id: 91b7
prompt: Show the user the design
check: user sign-off
next: show the user the work, then stop
";

pub(super) const CHECKING: &str = "\
CSV export
  passed  4. Write tests for the export as README.md states it
  active  5. Make every test pass
  locked  8. Draw the button beside the table's title
  locked  9. Show the user the running window
";

pub(super) const CHECKING_CURRENT: &str = "\
CSV export: running step 5 of 10
running: check
prompt: Make every test pass
check: command scripts/check test
next: stop
";

pub(super) const COMPLETE: &str = "\
CSV export
milestone 1: Export from the command line
chapter 1: Settle the export's contract
  passed  1. Show the user the design
  passed  2. Write the export command into README.md as the contract
  passed  3. Review README.md with the reviewer agent
chapter 2: Write the rows
  passed  4. Write tests for the export as README.md states it
  passed  5. Make every test pass
";

pub(super) const ROW_PASSED: &str = "S\n  passed  5. Make every test compile\n";
pub(super) const ROW_ACTIVE: &str = "S\n  active  5. Make every test pass\n";
pub(super) const ROW_RUNNING_CURRENT: &str = "S: running step 5 of 10\nrunning: check\nprompt: Make every test pass\ncheck: command scripts/check test\nnext: stop\n";
pub(super) const ROW_LOCKED: &str = "S\n  locked  7. Implement the export until every test passes\n";
pub(super) const ROW_SKIPPED: &str = "S\n  skipped 8. Run the benchmarks\n    reason   nothing from: git diff --name-only HEAD~1 -- src\n";
pub(super) const ROW_LONG: &str = "S\n  active  6. Review the implementation with the reviewer agent against the project's style guide too, fixing each finding it returns until it comes back clean (2 rounds)\n";
pub(super) const ROW_SIGN_OFF: &str = "S\n  active  9. Show the user the running window\n    stop     sign-off: Show the user the running window\n    asks     sign-off 91b7\n";
pub(super) const ROW_STUCK: &str = "S\n  active  5. Make every test pass\n    stop     stuck: failed 5 times, the last: scripts/check test exited 101\n";
pub(super) const ROW_UNSETTLED: &str = "S\n  active  6. Review the tests with the reviewer agent\n    stop     stuck: the contract names two column orders, and only the user can choose\n";
pub(super) const ROW_REJECTED: &str = "S\n  active  9. Show the user the running window (round 2)\n    round 1 / user\n      open     1. the button overlaps the table's title at 720 wide\n";
pub(super) const ROW_MARKS: &str = "S\n  locked  5. A command gate\n  locked  6. An agent review gate\n  locked  4. An agent builder gate\n  locked  9. A user gate\n  locked  11. No gate read yet\n";

pub(super) const FIXES: &str = "\
S
  active  6. Review the implementation with the reviewer agent (round 2)
    done     Reproduce each finding in a test
    active   Fix each finding until format, lint and tests pass
    locked   Review the fixes
    stopped  Ship the fix
";

pub(super) const FINDINGS: &str = "\
S
  active  6. Review the tests with the reviewer agent (round 4)
    round 1
      answered 1. medium harm, certain: tests/export.rs:41: The test passes when the header row is missing. (rule: the header row is written)
      answered 2. low harm, certain: tests/export.rs:58: The fixture could use a builder. (rule: tests share one fixture)
      skipped  1. low harm, doubtful: tests/export.rs:12: The name is long. (rule: names are short): doubtful
      skipped  2. medium harm, likely: tests/export.rs:30: The case asserts nothing. (rule: every row is written): asked again: line 61 compares the file
    round 2
    round 3
      open     1. high harm, likely: tests/export.rs:77: No test covers a value holding a comma and a quote. (rule: every value reads back)
      failed   asking again: it gave no answer
";

pub(super) const NEEDS_OPEN: &str = "\
S
chapter 1: Settle the export's contract
  passed  1. Show the user the design
chapter 2: Write the rows
  active  4. Write tests for the export
    stop     sign-off: Write tests for the export
    asks     sign-off 91b7
chapter 3: Add the export button
  locked  5. Make every test pass
chapter 4: Announce the export
    needs 1, 2, 3
  locked  8. Write the release note
";

pub(super) const NEEDS_MET: &str = "\
S
chapter 1: Settle the export's contract
  passed  1. Show the user the design
chapter 2: Write the rows
  passed  4. Write tests for the export
chapter 3: Add the export button
    began 1797741740736
    needs 1, 2
  active  5. Make every test pass
";

pub(super) const REVIEW_LOG: &str = "\
reviewer step 6: Review the tests with the reviewer agent, fixing each finding it returns until it comes back clean
ended 1797741740736 1797741923736 rejected
run: started 1797738023289 reviewer round 1
I'll read the new tests and check each against the contract in README.md.
tool: /bin/bash -lc \"git status --short; git diff -- tests/export.rs\"
tool: cargo test --test export -- --nocapture
tool+ cargo test --test export empty_table -- --nocapture --test-threads=1
tool exit 101
{\"tokens\":{\"new\":48210,\"cached\":912400}}
{\"verdict\":\"reject\",\"id\":\"<id>\",\"findings\":[{\"rule\":\"every row is written\",\"at\":\"tests/export.rs:41\",\"lines\":\"export(&rows);\",\"problem\":\"The test passes when the header row is missing.\",\"level\":\"certain\",\"harm\":\"medium\"},{\"rule\":\"every row is written\",\"at\":\"tests/export.rs:58\",\"lines\":\"export(&rows);\",\"problem\":\"The empty table case asserts nothing.\",\"level\":\"likely\",\"harm\":\"medium\"}]}
run: ended 1797738184289 rejected
run: started 1797738023289 reviewer 2 agy round 1
The tests read well and each one names what it checks.
{\"verdict\":\"approve\",\"id\":\"<id>\"}
run: ended 1797738111289 approved
run: started 1797738184300 second-opinion round 1
The case builds the empty table and compares the whole file.
{\"id\":\"<id>\",\"judged\":[{\"finding\":1,\"stands\":false,\"reason\":\"line 61 compares the file\"}]}
saga: skipped: medium harm, likely: tests/export.rs:58: The empty table case asserts nothing. (rule: every row is written): asked again: line 61 compares the file
run: ended 1797738241289 0 of 1 stand
run: started 1797741740736 reviewer round 2
The header row is covered now. One case from the contract is still missing.
{\"model\":\"claude-fable-5-2\"}
{\"tokens\":{\"new\":31650,\"cached\":2210048}}
{\"verdict\":\"reject\",\"id\":\"<id>\",\"findings\":[{\"rule\":\"every row is written\",\"at\":\"tests/export.rs:77\",\"lines\":\"export(&rows);\",\"problem\":\"No test covers a value holding a comma and a quote.\",\"level\":\"certain\",\"harm\":\"medium\"}]}
run: ended 1797741923736 rejected
";

pub(super) const SHORT_REVIEW_LOG: &str = "\
reviewer step 6: Review the export with the reviewer agent
ended 1797741800736 1797741860736 approved
run: started 1797741800736 reviewer round 1
The quoting holds for every value the contract names.
{\"verdict\":\"approve\",\"id\":\"<id>\"}
run: ended 1797741860736 approved
";

pub(super) const BUILD_LOG: &str = "\
builder step 7: Implement the export until every test passes
running 1797741740736
run: started 1797741740736 builder
The writer quotes nothing yet, so a comma splits its value in two.
Read src/export.rs
Edit src/export.rs
--- a/src/export.rs
+++ b/src/export.rs
@@ -12,6 +12,9 @@ fn write_value(out: &mut String, value: &str) {
 fn write_value(out: &mut String, value: &str) {
-  out.push_str(value);
+  let quoted = value.contains([',', '\"', '\\n']);
+  if quoted {
+    out.push('\"');
+  }
   out.push_str(&value.replace('\"', \"\\\"\\\"\"));
   if quoted {
     out.push('\"');
   }
\\ No newline at end of file
tool: cargo test --test export
";

pub(super) const CHECK_LOG: &str = "\
check step 5: Make every test pass
ended 1797741740736 1797741778736 check failed
run: started 1797741740736 check text round 1
tool: scripts/check test
tool+ running 12 tests
tool+ test a_value_holding_a_comma_is_quoted ... FAILED
tool+ changed lines no test runs: cover each in a test, or move the choice out of glue
tool+ test result: FAILED. 11 passed; 1 failed
tool exit 101
run: ended 1797741778736 check failed
run: started 1797741778736 check text round 2
tool: scripts/check test
run: ended 1797741790736 check timed out
";

pub(super) const ENDINGS_LOG: &str = "\
reviewer step 6: Review the tests with the reviewer agent
ended 1797741740736 1797741923736 escalated
run: started 1797741740736 reviewer round 1
run: ended 1797741778736 no verdict
run: started 1797741778736 reviewer round 2
{\"verdict\":\"escalate\",\"id\":\"<id>\",\"reason\":\"The contract and the design disagree on the column order, and only you can settle it.\"}
run: ended 1797741823736 escalated
run: started 1797741823736 reviewer round 3
{\"tokens\":{\"new\":90197,\"cached\":1403377}}
{\"verdict\":\"approve\",\"id\":\"<id>\"}
run: ended 1797741923736 approved
";

pub(super) const ISSUES: &str = r#"
{"id":"csv-12","title":"Quote a value holding a comma, a quote or a line break","status":"in_progress","priority":1,"labels":["export","bug"],"deps":["csv-9"],"link":null}
{"id":"csv-9","title":"Write the header row first","status":"closed","priority":1,"link":null}
{"id":"csv-15","title":"Add the export button beside the table's title","status":"open","priority":2,"labels":["window"],"deps":["csv-12","csv-14"],"link":"https://example.com/csv-15"}
{"id":"csv-14","title":"Let the table name its columns","status":"open","priority":2,"deps":["csv-9"],"link":null}
{"id":"csv-21","title":"Export only the selected rows","status":"open","priority":null,"deps":["csv-30"],"link":null}
"#;

pub(super) const MARKED: &[&str] = &[
  "1. high harm, certain: src/export.rs:41: A quote inside a value ends its field early. (rule: every value reads back)",
  "2. medium harm, likely: src/export.rs:58: A table with no matching row exports a header alone. (rule: the contract names every choice)",
  "3. low harm, doubtful: tests/export.rs:58: The fixture could use a builder. (rule: tests share one fixture): doubtful",
  "4. The words of a person carry no marks.",
];

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_step_that_was_worked_has_spent_tokens() {
    assert!(!spent(COMPLETE).is_empty() && spent(COMPLETE).lines().all(|line| line.starts_with("3 ")), "{}", spent(COMPLETE));
    assert_eq!(spent(RUNNING), TOKENS);
  }
}
