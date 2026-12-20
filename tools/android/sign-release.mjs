#!/usr/bin/env node
// Signs a release GitHub's runners built (.github/workflows/android-release.yml) with the
// release key. A release tag's run signs itself with it, in its `sign` job (the key comes from
// the `android-release` environment's secrets, which only a v* tag's run can read); the
// maintainer's computer is the fallback, with the key from its own keys folder.
//
//   node tools/android/sign-release.mjs --run <run id | latest> [--out <dir>]
//       [--expect-cert <sha256>] [--repo <owner/name>] [--any-branch]
//   node tools/android/sign-release.mjs --from <unsigned release folder> [--out <dir>] ...
//
// --run downloads the run's `android-release-unsigned` artifact (latest: the newest successful
// run for the commit checked out here), after checking the run is this repository's own
// android-release.yml, on main or a tag (--any-branch: any branch, to try the pipeline), for the
// commit checked out here, and then each file's build provenance (gh attestation verify: built
// by that workflow, from that commit, on GitHub's runners). --from takes a folder that
// `build-android.mjs release --unsigned` wrote instead (CI's signing job: the artifact of its
// own run).
//
// The key: the properties file MDM_ANDROID_KEYSTORE_PROPS names (the maintainer's computer), or,
// when MDM_ANDROID_KEYSTORE is set instead (CI), the keystore it names with
// MDM_ANDROID_KEY_ALIAS, MDM_ANDROID_STORE_PASSWORD and MDM_ANDROID_KEY_PASSWORD from the
// environment (tools/android/toolchain.mjs, keystoreFromEnv).
//
// Then: build-info.json must name the commit checked out and its versionCode, SHA256SUMS.txt
// must match every file, and the files must be the ones a release has (the same names the
// release build writes). Each APK is signed with apksigner (v1, v2 and v3, as the Gradle build
// signs them) and the AAB with jarsigner (SHA-256 digests, SHA384withRSA, as the Gradle build's
// signer does); the passwords go to those programs through their environment only, never on a
// command line. Signing must leave every entry of every file as it
// was (the AAB gains only its JAR signature's files). The signed release (--out,
// target/android-release by default, which must be empty) then has the same files and names as
// `build-android.mjs release` makes, and is checked with verify-release.mjs --expect-cert
// (the release certificate by default).
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import {
  BUILD_INFO,
  RELEASE_CERT_SHA256,
  checkSignatures,
  isJarSignatureEntry,
  readSums,
  releasePackages,
  sha256,
  signingChanges,
  writeSums,
} from "./release-files.mjs";
import { ROOT, apksignerCommand, buildTools, gitHead, gitVersionCode, keystoreFromEnv, keystoreProps, resolveJdk, resolveSdk, run } from "./toolchain.mjs";

const WIN = process.platform === "win32";
const WORKFLOW = ".github/workflows/android-release.yml";
const ARTIFACT = "android-release-unsigned";

const argv = process.argv.slice(2);
const option = (name, fallback) => {
  const v = argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined;
  return v === undefined || v.startsWith("--") ? fallback : v;
};

function fail(message) {
  console.error(`sign-release: ${message}`);
  process.exit(1);
}

function gh(args) {
  const r = run("gh", args, { maxBuffer: 1 << 26 });
  if (!r.ok) fail(`gh ${args.join(" ")}:\n${r.out}`);
  return r.out;
}

/** The run, checked to be this repository's release workflow for the commit checked out here. */
function checkRun(repo, id, head) {
  const r = JSON.parse(gh(["api", `repos/${repo}/actions/runs/${id}`]));
  const problems = [];
  if (r.path !== WORKFLOW) problems.push(`it is ${r.path}, not ${WORKFLOW}`);
  if (r.repository?.full_name !== repo || r.head_repository?.full_name !== repo) {
    problems.push(`it ran for ${r.head_repository?.full_name}, not ${repo}`);
  }
  if (r.status !== "completed" || r.conclusion !== "success") problems.push(`it is ${r.status}, ${r.conclusion ?? "not finished"}`);
  if (r.head_sha !== head) problems.push(`it built ${r.head_sha}, and ${head} is checked out here`);
  const tags = run("git", ["-C", ROOT, "tag", "--points-at", "HEAD"]).out.split(/\r?\n/).filter(Boolean);
  const released = r.head_branch === "main" || tags.includes(r.head_branch);
  if (!released && !argv.includes("--any-branch")) {
    problems.push(`it ran on ${r.head_branch}, not main or a tag of this commit (--any-branch to try the pipeline)`);
  }
  if (problems.length) fail(`run ${id} (${r.html_url}):\n  ${problems.join("\n  ")}`);
  console.log(`run ${id}: ${r.name}, ${r.event} on ${r.head_branch}, ${r.head_sha}, ${r.conclusion}`);
  return r;
}

function latestRun(repo, head) {
  const out = gh(["run", "list", "--repo", repo, "--workflow", path.basename(WORKFLOW), "--commit", head, "--status", "success", "--limit", "1", "--json", "databaseId"]);
  const id = JSON.parse(out)[0]?.databaseId;
  if (!id) fail(`no successful ${path.basename(WORKFLOW)} run for ${head}: start one (android/RELEASING.md)`);
  return String(id);
}

const head = gitHead();
if (!head) fail("no git checkout here");
const versionCode = gitVersionCode();
const repo = option("--repo", "anefzaoui/misterdownloadmanager");
const out = path.resolve(option("--out", path.join(ROOT, "target", "android-release")));
const expectCert = option("--expect-cert", RELEASE_CERT_SHA256).replaceAll(":", "").toLowerCase();
if (fs.existsSync(out) && fs.readdirSync(out).length) fail(`${out} isn't empty: pick another --out or empty it`);

const key = process.env.MDM_ANDROID_KEYSTORE ? keystoreFromEnv() : keystoreProps();
if (key.error) fail(`${key.error} (android/RELEASING.md, "The signing key")`);
const jdk = resolveJdk();
const sdk = resolveSdk();
if (!jdk || !sdk) fail("no JDK or no Android SDK: run tools/android/preflight.mjs");
const bt = buildTools(sdk.dir);
const apksigner = bt && apksignerCommand(bt, jdk);
if (!apksigner) fail("no apksigner (the SDK's build-tools)");
const zipalign = path.join(bt, `zipalign${WIN ? ".exe" : ""}`);
const jarsigner = path.join(jdk.home, "bin", `jarsigner${WIN ? ".exe" : ""}`);

// The unsigned release: downloaded from the run, or a folder given.
let from;
let downloaded = null;
if (argv.includes("--run")) {
  let id = option("--run", "latest");
  if (id === "latest") id = latestRun(repo, head);
  checkRun(repo, id, head);
  downloaded = `${out}.unsigned-${id}`;
  fs.rmSync(downloaded, { recursive: true, force: true });
  fs.mkdirSync(downloaded, { recursive: true });
  console.log(`downloading ${ARTIFACT} into ${downloaded}`);
  gh(["run", "download", id, "--repo", repo, "--name", ARTIFACT, "--dir", downloaded]);
  from = downloaded;
} else if (argv.includes("--from")) {
  from = path.resolve(option("--from", ""));
} else {
  fail("usage: node tools/android/sign-release.mjs --run <id|latest> | --from <dir> [--out <dir>] [--expect-cert <sha256>]");
}
if (!fs.existsSync(path.join(from, BUILD_INFO))) fail(`${from} has no ${BUILD_INFO}: not an unsigned release`);

// What it was built from, and that it is whole.
const info = JSON.parse(fs.readFileSync(path.join(from, BUILD_INFO), "utf8"));
if (info.commit !== head) fail(`it was built from ${info.commit}, and ${head} is checked out here`);
if (info.versionCode !== versionCode) fail(`its versionCode is ${info.versionCode}, this commit's ${versionCode}`);
const unsignedPackages = releasePackages({ versionName: info.versionName, abis: info.abis, unsigned: true });
const signedPackages = releasePackages({ versionName: info.versionName, abis: info.abis, unsigned: false });
const meta = ["release-name.txt", "release-notes.txt"];
const expected = [...unsignedPackages.map((p) => p.name), ...meta, BUILD_INFO, "SHA256SUMS.txt"].sort();
const present = fs.readdirSync(from).sort();
if (JSON.stringify(present) !== JSON.stringify(expected)) {
  fail(`${from} has ${present.join(", ")}\n  a release has ${expected.join(", ")}`);
}
const sums = readSums(from);
for (const f of present.filter((f) => f !== "SHA256SUMS.txt")) {
  if (sums[f] !== sha256(path.join(from, f))) fail(`${f} doesn't match SHA256SUMS.txt`);
}
console.log(`${info.versionName} (${info.versionCode}), ${info.abis.join(" ")}, cargo profile ${info.cargoProfile}, ${info.run ?? "built locally"}: ${present.length} files match SHA256SUMS.txt`);

if (downloaded) {
  // Build provenance: each file built by the workflow, from this commit, on GitHub's runners.
  for (const p of unsignedPackages) {
    gh([
      "attestation", "verify", path.join(from, p.name), "--repo", repo,
      "--signer-workflow", `github.com/${repo}/${WORKFLOW}`,
      "--source-digest", head, "--deny-self-hosted-runners",
    ]);
    console.log(`provenance  ${p.name}: built by ${WORKFLOW} from ${head.slice(0, 12)}`);
  }
}

// Signing. The passwords reach apksigner and jarsigner through their environment only.
const env = { ...process.env, MDM_SIGN_STORE_PASS: key.passwords.store, MDM_SIGN_KEY_PASS: key.passwords.key };
fs.mkdirSync(out, { recursive: true });
const signedFiles = [];
for (let i = 0; i < unsignedPackages.length; i++) {
  const src = path.join(from, unsignedPackages[i].name);
  const dst = path.join(out, signedPackages[i].name);
  let r;
  if (unsignedPackages[i].kind === "apk") {
    const aligned = run(zipalign, ["-c", "-P", "16", "4", src]);
    if (!aligned.ok) fail(`${path.basename(src)} isn't zip-aligned:\n${aligned.out.slice(-2000)}`);
    r = run(apksigner[0], [
      ...apksigner[1], "sign", "--ks", key.store, "--ks-key-alias", key.alias,
      "--ks-pass", "env:MDM_SIGN_STORE_PASS", "--key-pass", "env:MDM_SIGN_KEY_PASS",
      "--v1-signing-enabled", "true", "--v2-signing-enabled", "true", "--v3-signing-enabled", "true",
      "--v4-signing-enabled", "false", "--out", dst, src,
    ], { env, maxBuffer: 1 << 26 });
  } else {
    r = run(jarsigner, [
      "-keystore", key.store, "-storepass:env", "MDM_SIGN_STORE_PASS", "-keypass:env", "MDM_SIGN_KEY_PASS",
      "-digestalg", "SHA-256", "-sigalg", "SHA384withRSA", "-signedjar", dst, src, key.alias,
    ], { env, maxBuffer: 1 << 26 });
  }
  if (!r.ok) fail(`signing ${path.basename(src)} failed:\n${r.out.slice(-2000)}`);
  // Nothing but the signature may differ.
  const c = signingChanges(src, dst);
  // A JAR signature's own files may appear or change: jarsigner's on the AAB, v1's on an APK.
  const isAab = unsignedPackages[i].kind === "aab";
  const changed = c.changed.filter((n) => !isJarSignatureEntry(n));
  const added = c.added.filter((n) => !isJarSignatureEntry(n));
  if (changed.length || c.removed.length || added.length) {
    fail(`signing ${path.basename(src)} changed its contents: changed ${changed.join(", ") || "none"}; removed ${c.removed.join(", ") || "none"}; added ${added.join(", ") || "none"}`);
  }
  if (!isAab) {
    const aligned = run(zipalign, ["-c", "-P", "16", "4", dst]);
    if (!aligned.ok) fail(`${path.basename(dst)} isn't zip-aligned after signing:\n${aligned.out.slice(-2000)}`);
  }
  console.log(`signed  ${signedPackages[i].name}: ${c.count} entries as built${c.added.length ? `, + ${c.added.join(", ")}` : ""}`);
  signedFiles.push(dst);
}
const cert = checkSignatures({ jdk, apksigner }, signedFiles);
if (cert !== expectCert) fail(`they are signed with ${cert}, not the expected ${expectCert}`);
for (const f of meta) fs.copyFileSync(path.join(from, f), path.join(out, f));
const outSums = writeSums(out);
console.log(`\n${out}:\n${outSums.map((s) => `  ${s}`).join("\n")}\n`);

// The release's own checks, as for a release built here.
const verify = spawnSync(
  process.execPath,
  [path.join(ROOT, "tools", "android", "verify-release.mjs"), out, "--expect-cert", expectCert, "--abis", info.abis.join(",")],
  { stdio: "inherit" },
);
if (verify.status !== 0) fail("verify-release.mjs failed");
if (downloaded) fs.rmSync(downloaded, { recursive: true, force: true });
console.log(`\nSigned release: ${out}`);
