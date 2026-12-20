import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { abiProblems, assetApks, assetNames, layoutProblems, makeAssets, sumsName, sumsText, tagVersion } from "./attach-release.mjs";
import { apkPart, missingAbis, releasePackages, sha256 } from "./release-files.mjs";
import { ABIS } from "./toolchain.mjs";

/** A zip (stored, no compression) holding the named entries, each with a few bytes. */
function writeZip(file, names) {
  const locals = [];
  const central = [];
  let offset = 0;
  for (const n of names) {
    const name = Buffer.from(n, "utf8");
    const data = Buffer.from(`contents of ${n}`);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(name.length, 26);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt32LE(data.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(name.length, 28);
    cd.writeUInt32LE(offset, 42);
    locals.push(local, name, data);
    central.push(cd, name);
    offset += local.length + name.length + data.length;
  }
  const cdBuf = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(names.length, 8);
  end.writeUInt16LE(names.length, 10);
  end.writeUInt32LE(cdBuf.length, 12);
  end.writeUInt32LE(offset, 16);
  fs.writeFileSync(file, Buffer.concat([...locals, cdBuf, end]));
}

const libs = (abis) => abis.map((a) => `lib/${a}/libmdm.so`);

// The Android files a release attaches from now on: the universal APK (0.6.1's name for it, the
// one the website links) and its sums file. 0.6.0 and 0.6.1 also had an APK per ABI; no longer.
const V062 = ["MisterDownloadManager-0.6.2-android-SHA256SUMS.txt", "MisterDownloadManager-0.6.2-android-universal.apk"];

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "mdm-attach-test-"));
}

/** A signed release folder as sign-release.mjs writes it, with made-up contents. */
function signedRelease(version) {
  const dir = tempDir();
  const names = [
    `MisterDownloadManager-${version}-android-play.aab`,
    `MisterDownloadManager-${version}-android-universal.apk`,
    "release-name.txt",
    "release-notes.txt",
    "SHA256SUMS.txt",
  ];
  for (const n of names) fs.writeFileSync(path.join(dir, n), `contents of ${n}`);
  return dir;
}

test("one APK, the universal one, named as 0.6.1's release named it", () => {
  assert.deepEqual(assetNames("0.6.2"), V062);
  assert.deepEqual(assetApks("0.6.2"), [V062[1]]);
  assert.equal(sumsName("0.6.2"), V062[0]);
});

test("a release build makes the AAB and one APK: universal for every ABI, else named for its one ABI", () => {
  const all = Object.keys(ABIS);
  assert.ok(all.length > 1);
  assert.deepEqual(releasePackages({ versionName: "0.6.2", abis: all, unsigned: false }), [
    { name: "MisterDownloadManager-0.6.2-android-play.aab", kind: "aab", part: "play" },
    { name: "MisterDownloadManager-0.6.2-android-universal.apk", kind: "apk", part: "universal" },
  ]);
  assert.deepEqual(
    releasePackages({ versionName: "0.6.2", abis: ["x86_64"], unsigned: true }).map((p) => p.name),
    ["MisterDownloadManager-0.6.2-android-play-unsigned.aab", "MisterDownloadManager-0.6.2-android-x86_64-unsigned.apk"],
  );
});

test("a build missing an ABI is never named universal: it is named for the ABIs it holds", () => {
  const all = Object.keys(ABIS);
  assert.equal(apkPart(all), "universal");
  assert.equal(apkPart([...all].reverse()), "universal");
  assert.equal(apkPart(["x86_64"]), "x86_64");
  // Two of three (and one ABI twice) hold fewer than every ABI: not the release's APK.
  assert.equal(apkPart(["x86_64", "arm64-v8a"]), "arm64-v8a+x86_64");
  assert.equal(apkPart(["x86_64", "x86_64"]), "x86_64");
  const two = releasePackages({ versionName: "0.6.2", abis: ["arm64-v8a", "armeabi-v7a"], unsigned: false });
  assert.equal(two[1].name, "MisterDownloadManager-0.6.2-android-arm64-v8a+armeabi-v7a.apk");
  assert.ok(!assetApks("0.6.2").includes(two[1].name));
  for (const bad of [[], ["mips"], [...all, "x86"]]) assert.throws(() => apkPart(bad), /each must be one of/, String(bad));
});

test("the universal APK is checked for every ABI's libmdm.so, whatever its name says", () => {
  const dir = tempDir();
  const apk = path.join(dir, assetApks("0.7.0")[0]);
  try {
    writeZip(apk, ["AndroidManifest.xml", "classes.dex", ...libs(Object.keys(ABIS))]);
    assert.deepEqual(missingAbis(apk), []);
    assert.deepEqual(abiProblems(dir, "0.7.0"), []);
    // An arm64-v8a + x86_64 build renamed universal: refused, naming what it lacks.
    writeZip(apk, ["AndroidManifest.xml", ...libs(["arm64-v8a", "x86_64"]), "lib/armeabi-v7a/libother.so"]);
    assert.deepEqual(missingAbis(apk), ["armeabi-v7a"]);
    assert.match(abiProblems(dir, "0.7.0").join(), /has no lib\/armeabi-v7a\/libmdm\.so: not a universal APK/);
    writeZip(apk, ["AndroidManifest.xml"]);
    assert.deepEqual(missingAbis(apk), Object.keys(ABIS));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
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
    assert.equal(sums, `${sha256(path.join(out, "MisterDownloadManager-0.7.0-android-universal.apk"))}  MisterDownloadManager-0.7.0-android-universal.apk\n`);
    // Another version's names, a changed APK, a missing file, a file too many (an APK per ABI,
    // as 0.6.1 had, or the AAB): each refused.
    assert.notDeepEqual(layoutProblems(out, "0.7.1"), []);
    const apk = path.join(out, "MisterDownloadManager-0.7.0-android-universal.apk");
    fs.appendFileSync(apk, "!");
    assert.match(layoutProblems(out, "0.7.0").join(), /doesn't list the APK's SHA-256/);
    fs.rmSync(apk);
    assert.match(layoutProblems(out, "0.7.0").join(), /the release's files are/);
    fs.writeFileSync(apk, "x");
    const perAbi = path.join(out, "MisterDownloadManager-0.7.0-android-arm64-v8a.apk");
    fs.writeFileSync(perAbi, "x");
    assert.match(layoutProblems(out, "0.7.0").join(), /the release's files are/);
    fs.rmSync(perAbi);
    fs.writeFileSync(path.join(out, "MisterDownloadManager-0.7.0-android-play.aab"), "x");
    assert.match(layoutProblems(out, "0.7.0").join(), /the release's files are/);
    // Never into a folder that holds something.
    assert.throws(() => makeAssets(signed, out), /isn't empty/);
  } finally {
    fs.rmSync(signed, { recursive: true, force: true });
    fs.rmSync(path.dirname(out), { recursive: true, force: true });
  }
});
