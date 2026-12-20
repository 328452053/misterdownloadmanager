import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { assetNames, layoutProblems, makeAssets, sumsName, sumsText, tagVersion } from "./attach-release.mjs";
import { sha256 } from "./release-files.mjs";

// The Android files 0.6.1's GitHub release has (attached by hand): the names the website links.
const V061 = [
  "MisterDownloadManager-0.6.1-android-SHA256SUMS.txt",
  "MisterDownloadManager-0.6.1-android-arm64-v8a.apk",
  "MisterDownloadManager-0.6.1-android-armeabi-v7a.apk",
  "MisterDownloadManager-0.6.1-android-universal.apk",
  "MisterDownloadManager-0.6.1-android-x86_64.apk",
];

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "mdm-attach-test-"));
}

/** A signed release folder as sign-release.mjs writes it, with made-up contents. */
function signedRelease(version) {
  const dir = tempDir();
  const names = [
    `MisterDownloadManager-${version}-android-play.aab`,
    ...["arm64-v8a", "armeabi-v7a", "x86_64", "universal"].map((p) => `MisterDownloadManager-${version}-android-${p}.apk`),
    "release-name.txt",
    "release-notes.txt",
    "SHA256SUMS.txt",
  ];
  for (const n of names) fs.writeFileSync(path.join(dir, n), `contents of ${n}`);
  return dir;
}

test("the files are named as 0.6.1's release has them", () => {
  assert.deepEqual(assetNames("0.6.1"), V061);
  assert.equal(sumsName("0.6.1"), V061[0]);
});

test("the sums file: sorted `<sha256>  <name>` lines, LF", () => {
  assert.equal(sumsText({ "b.apk": "2".repeat(64), "a.apk": "1".repeat(64) }), `${"1".repeat(64)}  a.apk\n${"2".repeat(64)}  b.apk\n`);
});

test("only a release's tag names a version", () => {
  assert.equal(tagVersion("v0.6.1"), "0.6.1");
  for (const t of ["0.6.1", "v0.6.1-pre.1", "v0.6", "refs/tags/v0.6.1", "", null, undefined]) assert.equal(tagVersion(t), null, String(t));
});

test("a signed release makes the release's files, and only those", () => {
  const signed = signedRelease("0.7.0");
  const out = path.join(tempDir(), "assets");
  try {
    assert.equal(makeAssets(signed, out), "0.7.0");
    assert.deepEqual(fs.readdirSync(out).sort(), assetNames("0.7.0"));
    assert.deepEqual(layoutProblems(out, "0.7.0"), []);
    const sums = fs.readFileSync(path.join(out, sumsName("0.7.0")), "utf8");
    assert.match(sums, new RegExp(`^${sha256(path.join(out, "MisterDownloadManager-0.7.0-android-arm64-v8a.apk"))}  MisterDownloadManager-0\\.7\\.0-android-arm64-v8a\\.apk$`, "m"));
    assert.equal(sums.split("\n").filter(Boolean).length, 4);
    // Another version's names, a changed APK, a missing file, a file too many: each refused.
    assert.notDeepEqual(layoutProblems(out, "0.7.1"), []);
    const apk = path.join(out, "MisterDownloadManager-0.7.0-android-x86_64.apk");
    fs.appendFileSync(apk, "!");
    assert.match(layoutProblems(out, "0.7.0").join(), /doesn't list the APKs' SHA-256/);
    fs.rmSync(apk);
    assert.match(layoutProblems(out, "0.7.0").join(), /the release's files are/);
    fs.writeFileSync(apk, "x");
    fs.writeFileSync(path.join(out, "MisterDownloadManager-0.7.0-android-play.aab"), "x");
    assert.match(layoutProblems(out, "0.7.0").join(), /the release's files are/);
    // Never into a folder that holds something.
    assert.throws(() => makeAssets(signed, out), /isn't empty/);
  } finally {
    fs.rmSync(signed, { recursive: true, force: true });
    fs.rmSync(path.dirname(out), { recursive: true, force: true });
  }
});
