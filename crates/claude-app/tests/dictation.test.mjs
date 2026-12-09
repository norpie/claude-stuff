// Where dictated words go in the composer (ui/dictation.js): `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/dictation.js", import.meta.url), "utf8");
const context = vm.createContext({ invoke: async () => ({}) });
const { insertAt } = vm.runInContext(`${source}\nDictation;`, context);

const at = (text, start, end, said) => {
  const r = insertAt(text, start, end, said);
  return [r.text, r.cursor];
};

test("into an empty composer", () => {
  assert.deepEqual(at("", 0, 0, "hello there"), ["hello there", 11]);
});

test("after a word gets a space between", () => {
  assert.deepEqual(at("fix the bug", 11, 11, "in main"), ["fix the bug in main", 19]);
});

test("after a space or a newline adds none", () => {
  assert.deepEqual(at("fix ", 4, 4, "it"), ["fix it", 6]);
  assert.deepEqual(at("fix\n", 4, 4, "it"), ["fix\nit", 6]);
});

test("before a word gets a space, and the cursor stays after the new words", () => {
  assert.deepEqual(at("world", 0, 0, "hello"), ["hello world", 5]);
});

test("between two words of one run gets a space on both sides", () => {
  assert.deepEqual(at("abcd", 2, 2, "x"), ["ab x cd", 4]);
});

test("next to existing spaces adds none", () => {
  assert.deepEqual(at("ab cd", 2, 2, "x y"), ["ab x y cd", 6]);
});

test("a selection is replaced", () => {
  assert.deepEqual(at("keep this part", 5, 9, "that"), ["keep that part", 9]);
  assert.deepEqual(at("keep XX end", 5, 7, "it"), ["keep it end", 7]);
});

test("a reversed selection works the same", () => {
  assert.deepEqual(at("keep this part", 9, 5, "that"), ["keep that part", 9]);
});

test("no space goes before closing punctuation or after an opening bracket", () => {
  assert.deepEqual(at("hello, world", 5, 5, "there"), ["hello there, world", 11]);
  assert.deepEqual(at("(ok)", 1, 1, "yes"), ["(yes ok)", 4]);
  assert.deepEqual(at("(", 1, 1, "yes"), ["(yes", 4]);
  assert.deepEqual(at("what", 4, 4, "now?"), ["what now?", 9]);
});

test("the words are trimmed, and nothing said changes nothing", () => {
  assert.deepEqual(at("a b", 3, 3, "  there \n"), ["a b there", 9]);
  assert.deepEqual(at("a b", 1, 2, ""), ["a b", 1]);
  assert.deepEqual(at("a b", 1, 2, "   "), ["a b", 1]);
});

test("a position past the end is the end", () => {
  assert.deepEqual(at("abc", 99, 99, "d"), ["abc d", 5]);
});
