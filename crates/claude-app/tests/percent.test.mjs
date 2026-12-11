// Usage percents (ui/percent.js, and the desktop window's copy): `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const formatter = (path, name = "fmtPct") => {
  const own = new RegExp(`^function ${name}\\(.*?^}`, "ms");
  return vm.runInNewContext(`${own.exec(read(path))[0]}\n${name};`);
};

for (const [name, path] of [["the app", "../ui/percent.js"], ["the desktop window", "../../claude-usage-app/ui/app.js"]]) {
  const fmtPct = formatter(path);

  test(`${name}: one decimal, whole percents too`, () => {
    assert.deepEqual([95, 100, 10.64, 2.46, 0.156, 0.05].map(fmtPct),
      ["95.0%", "100.0%", "10.6%", "2.5%", "0.2%", "0.1%"]);
  });

  test(`${name}: a share too small for a tenth isn't shown as none`, () => {
    assert.deepEqual([0.049, 0.014, 0.0004].map(fmtPct), ["<0.1%", "<0.1%", "<0.1%"]);
    assert.equal(fmtPct(0), "0%");
  });

  test(`${name}: no figure is a dash`, () => {
    assert.equal(fmtPct(null), "–");
    assert.equal(fmtPct(undefined), "–");
  });
}

test("a session's share: one decimal from 1%, up to three below it", () => {
  const fmtShare = formatter("../ui/percent.js", "fmtShare");
  assert.deepEqual([12.34, 1, 0.1234, 0.05, 0.0012].map(fmtShare), ["12.3%", "1.0%", "0.123%", "0.05%", "0.001%"]);
  assert.equal(fmtShare(0.0004), "<0.001%");
  assert.equal(fmtShare(0), "0%");
  assert.equal(fmtShare(undefined), "0%");
});
