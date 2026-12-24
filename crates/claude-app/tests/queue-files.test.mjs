// The queue page's file helpers (ui/queue.js): `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/queue.js", import.meta.url), "utf8");
const part = (re) => re.exec(source)[0];
const helpers = vm.runInNewContext(
  `${part(/^function humanSize\(.*?^}/ms)}\n${part(/^const QUEUE_IMAGE_MAX.*$/m)}\n${part(/^function isInlineImage\(.*?^}/ms)}\n${part(/^function fileCount\(.*?^}/ms)}\n${part(/^function isDownloading\(.*?^}/ms)}\n${part(/^function downloadPercent\(.*?^}/ms)}\n${part(/^function progressText\(.*?^}/ms)}\n({ humanSize, isInlineImage, fileCount, isDownloading, downloadPercent, progressText });`,
);

test("sizes read in B, KB and MB like the terminal's", () => {
  assert.deepEqual([512, 1024, 245_760, 2_621_440].map(helpers.humanSize),
    ["512 B", "1 KB", "240 KB", "2.5 MB"]);
});

test("only images up to 20 MB show inline", () => {
  assert.equal(helpers.isInlineImage({ media_type: "image/png", size: 18 }), true);
  assert.equal(helpers.isInlineImage({ media_type: "image/png", size: 20_000_001 }), false);
  assert.equal(helpers.isInlineImage({ media_type: "application/vnd.android.package-archive", size: 5 }), false);
});

test("a row counts its item's files", () => {
  assert.deepEqual([{}, { files: [] }, { files: [{}] }, { files: [{}, {}, {}] }].map(helpers.fileCount),
    [null, null, "1 file", "3 files"]);
});

test("only a running or saving download shows progress", () => {
  assert.deepEqual([undefined, { state: "running" }, { state: "saving" }, { state: "done" }, { state: "failed" }].map(helpers.isDownloading),
    [false, true, true, false, false]);
});

test("a download's percent is floored, and 100 only with every byte", () => {
  assert.deepEqual([[0, 1000], [429, 1000], [999, 1000], [1000, 1000], [1001, 1000], [0, 0]]
    .map(([got, size]) => helpers.downloadPercent({ got, size })), [0, 42, 99, 100, 100, 100]);
});

test("a download's bar says its percent, then that it is saving", () => {
  assert.equal(helpers.progressText({ state: "running", got: 420, size: 1000 }), "42%");
  assert.equal(helpers.progressText({ state: "saving", got: 1000, size: 1000 }), "Saving…");
});
