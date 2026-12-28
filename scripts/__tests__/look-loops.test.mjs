import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { collect, compare, countWaits, tapsInLooks } from "../check-look-loops.mjs";

test("counts waits in production code only", () => {
  const source = [
    "fn a() { cancel.wait(Duration::from_millis(300)); self.clock.sleep(POLL); }",
    "// cancel.wait(old)",
    "fn b() { std::thread::sleep(remaining); m.wait(\"page\", 6)?; }",
    "#[cfg(test)]",
    "mod tests { fn c() { std::thread::sleep(x); } }",
  ].join("\n");
  assert.equal(countWaits(source), 3);
});

test("a new wait fails, and a removed one lowers the record", () => {
  const allowed = { "a.rs": 2, "b.rs": 1 };
  assert.deepEqual(compare({ "a.rs": 2, "b.rs": 1 }, allowed), { more: [], fewer: [] });
  assert.match(compare({ "a.rs": 3, "b.rs": 1 }, allowed).more[0], /a\.rs: 3 waits, 2 allowed/);
  assert.equal(compare({ "a.rs": 2, "b.rs": 1, "new.rs": 1 }, allowed).more.length, 1);
  assert.deepEqual(compare({ "a.rs": 2 }, allowed).fewer, ["b.rs"]);
});

test("a tap inside a look is found, one beside it is not", () => {
  const source = [
    "m.tap(START)?;",
    "m.matching(|m| { let level = m.level()?; Ok(level.then_some(())) })?;",
    "m.matching(|m| {",
    "    m.clear_autofill(|| false)?;",
    "    Ok(Some(()))",
    "})?;",
    "watch_page(PAGE, |_| { self.tap(p)?; Ok(Look::Seen(())) })",
    "m.matching_cleared(stopped, |m| { m.tap_element(\"ok\")?; Ok(Some(())) })?;",
    "let read = |m: &mut Menu| {",
    "    m.tap(START)?;",
    "    Ok(Some(()))",
    "};",
    "m.matching(read)?;",
    "m.tap(START)?;",
  ].join("\n");
  assert.deepEqual(tapsInLooks(source), [3, 7, 8, 9]);
});

test("the source keeps to its record", () => {
  const root = fileURLToPath(new URL("../..", import.meta.url));
  const allowed = JSON.parse(readFileSync(new URL("../look-loops.json", import.meta.url), "utf8"));
  const touched = [];
  assert.deepEqual(compare(collect(root, touched), allowed), { more: [], fewer: [] });
  assert.deepEqual(touched, []);
});
