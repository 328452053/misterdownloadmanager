#!/usr/bin/env node
// The Android files of a GitHub release: the full edition's one APK,
// MisterDownloadManager-<version>-android-universal.apk (every ABI's libraries in it), and its own
// MisterDownloadManager-<version>-android-SHA256SUMS.txt (the website's APK button links it:
// tools/website/build.py, apk_out()). 0.6.0 and 0.6.1 also had an APK per ABI; from the release
// after them, the universal one only (the owner, 2026-12-20: one file, no confusion).
//
//   node tools/android/attach-release.mjs --assets-from <signed release> --out <dir>
//       [--expect-cert <sha256>] [--tag vX.Y.Z]
//   node tools/android/attach-release.mjs --tag vX.Y.Z (--dir <dir> | --find-run <commit>)
//       [--expect-cert <sha256>] [--repo <owner/name>] [--no-pages] [--dry-run]
//
// --assets-from takes the folder sign-release.mjs wrote and copies its APK into --out with the
// sums file beside it (--tag: the release must be that tag's version), then checks them.
//
// --tag attaches them to that tag's GitHub release. Two workflows run on a release tag:
// release.yml publishes the release (after the Windows signing, which may wait hours for the
// maintainer's approval) and android-release.yml signs the Android release (about 40 minutes).
// Each calls this once it has done its part, and whichever comes second attaches the files, so
// neither waits for the other: android-release.yml's `attach` job with --dir (its own signed
// files) exits quietly while the release doesn't exist yet; release.yml's publish job, right
// after it published the release, with --find-run (that tag's android-release.yml run for the
// commit, and its `android-release-signed` artifact) exits quietly while that run hasn't signed.
// android-release.yml uploads the artifact before it looks for the release, and release.yml
// publishes before it looks for the artifact, so one of the two always finds the other's part.
//
// Before anything is uploaded, the files are checked: exactly the APK and the sums file, named
// for the tag's version, the sums matching, the APK holding lib/<abi>/libmdm.so for every ABI
// (toolchain.mjs's ABIS), the APK's signature verifying (apksigner) and
// carrying the release certificate (RELEASE_CERT_SHA256, or --expect-cert). A file already on
// the release with the same contents is left as it is; one with other contents stops it (never
// replaced: deleting a published file is the maintainer's decision). Once a file was added, the
// website's rebuild (pages.yml) starts, whoever attached it (a workflow, or the maintainer's
// computer): its APK button links the release's APK only once a build has seen it there, and
// links the releases page until then. --no-pages leaves the website alone; --pages, which older
// command lines pass, is the default. --dry-run checks and says what it would upload, and
// changes nothing.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { RELEASE_CERT_SHA256, checkSignatures, missingAbis, releasePackages, sha256 } from "./release-files.mjs";
import { ABIS, apksignerCommand, buildTools, resolveJdk, resolveSdk, run } from "./toolchain.mjs";

const WORKFLOW = "android-release.yml";
export const ARTIFACT = "android-release-signed";

/** The sums file's name for a version. */
export function sumsName(version) {
  return `MisterDownloadManager-${version}-android-SHA256SUMS.txt`;
}

/** The APK a release attaches (the universal one: all ABIs, as a release is built), as a list. */
export function assetApks(version) {
  return releasePackages({ versionName: version, abis: Object.keys(ABIS), unsigned: false })
    .filter((p) => p.kind === "apk")
    .map((p) => p.name)
    .sort();
}

/** Every file a release attaches: the APK and the sums file, sorted. */
export function assetNames(version) {
  return [...assetApks(version), sumsName(version)].sort();
}

/** The sums file's text for { name: sha256 }: `<sha256>  <name>` lines sorted by name, LF. */
export function sumsText(hashes) {
  return Object.keys(hashes)
    .sort()
    .map((n) => `${hashes[n]}  ${n}\n`)
    .join("");
}

/** The version a tag names (vX.Y.Z), or null if it isn't a release's tag. */
export function tagVersion(tag) {
  const m = /^v(\d+\.\d+\.\d+)$/.exec(tag ?? "");
  return m ? m[1] : null;
}

/** The version of a signed release folder, from its AAB's name. */
export function signedVersion(dir) {
  const aabs = fs.readdirSync(dir).map((f) => /^MisterDownloadManager-(.+)-android-play\.aab$/.exec(f)).filter(Boolean);
  if (aabs.length !== 1) throw new Error(`${dir} holds ${aabs.length} signed AABs, not one: not a signed release`);
  return aabs[0][1];
}

/**
 * Problems with an assets folder's names and sums for a version (signatures apart); [] when it
 * is whole: exactly assetNames(version), and the sums file listing each APK with its SHA-256.
 */
export function layoutProblems(dir, version) {
  const problems = [];
  const expected = assetNames(version);
  const present = fs.readdirSync(dir).sort();
  if (JSON.stringify(present) !== JSON.stringify(expected)) {
    return [`${dir} has ${present.join(", ") || "nothing"}; the release's files are ${expected.join(", ")}`];
  }
  const hashes = Object.fromEntries(assetApks(version).map((n) => [n, sha256(path.join(dir, n))]));
  const sums = fs.readFileSync(path.join(dir, sumsName(version)), "utf8");
  if (sums !== sumsText(hashes)) problems.push(`${sumsName(version)} doesn't list the APK's SHA-256 as it is`);
  return problems;
}

function signingTools() {
  const jdk = resolveJdk();
  const sdk = resolveSdk();
  const bt = sdk && buildTools(sdk.dir);
  const apksigner = jdk && bt && apksignerCommand(bt, jdk);
  if (!apksigner) throw new Error("no JDK, Android SDK or apksigner here: run tools/android/preflight.mjs");
  return { jdk, apksigner };
}

/**
 * Problems with what the APK carries; [] when it holds libmdm.so for every ABI of ABIS, as the
 * universal APK must. Its name alone (releasePackages names a build "universal" only for every
 * ABI) is checked again from its contents: a renamed or hand-made file can't pass.
 */
export function abiProblems(dir, version) {
  return assetApks(version).flatMap((n) => {
    const missing = missingAbis(path.join(dir, n));
    return missing.length ? [`${n} has no ${missing.map((a) => `lib/${a}/libmdm.so`).join(", ")}: not a universal APK`] : [];
  });
}

/** Checks an assets folder whole: names, sums, every ABI's library, and every APK signed with expectCert. */
export function checkAssets(dir, version, expectCert) {
  const problems = layoutProblems(dir, version);
  if (problems.length) throw new Error(problems.join("\n"));
  const abis = abiProblems(dir, version);
  if (abis.length) throw new Error(abis.join("\n"));
  const cert = checkSignatures(signingTools(), assetApks(version).map((n) => path.join(dir, n)));
  if (cert !== expectCert) throw new Error(`the APK is signed with ${cert}, not the expected ${expectCert}`);
  console.log(`${dir}: ${assetNames(version).length} files, the sums match, the APK signed with ${cert}`);
}

/** Copies a signed release's APK into out with its sums file. */
export function makeAssets(signed, out) {
  const version = signedVersion(signed);
  if (fs.existsSync(out) && fs.readdirSync(out).length) throw new Error(`${out} isn't empty`);
  fs.mkdirSync(out, { recursive: true });
  const hashes = {};
  for (const n of assetApks(version)) {
    const src = path.join(signed, n);
    if (!fs.existsSync(src)) throw new Error(`${signed} has no ${n}`);
    fs.copyFileSync(src, path.join(out, n));
    hashes[n] = sha256(path.join(out, n));
  }
  fs.writeFileSync(path.join(out, sumsName(version)), sumsText(hashes));
  return version;
}

// --- GitHub ---------------------------------------------------------------------------------

function gh(args, what) {
  const r = run("gh", args, { maxBuffer: 1 << 26 });
  if (!r.ok) throw new Error(`${what}: gh ${args.join(" ")}\n${r.out}`);
  return r.out;
}

/** The tag's published release ({ html_url, assets }), or null while there is none. */
function releaseOf(repo, tag) {
  const r = run("gh", ["api", `repos/${repo}/releases/tags/${tag}`], { maxBuffer: 1 << 26 });
  if (r.ok) return JSON.parse(r.out);
  if (/HTTP 404|Not Found/.test(r.out)) return null;
  throw new Error(`the release ${tag}: ${r.out}`);
}

/**
 * The tag's android-release.yml run for commit and its signed files, downloaded into dir; null
 * while that run hasn't uploaded them (it attaches them itself once it has).
 */
function filesOfRun(repo, tag, commit, dir) {
  const runs = JSON.parse(gh(["api", `repos/${repo}/actions/workflows/${WORKFLOW}/runs?event=push&head_sha=${commit}&per_page=20`], "the Android release's runs")).workflow_runs
    .filter((r) => r.head_branch === tag && r.head_sha === commit && r.repository?.full_name === repo && r.head_repository?.full_name === repo && r.path === `.github/workflows/${WORKFLOW}`);
  for (const r of runs) {
    const artifacts = JSON.parse(gh(["api", `repos/${repo}/actions/runs/${r.id}/artifacts?per_page=100`], "its artifacts")).artifacts
      .filter((a) => a.name === ARTIFACT && !a.expired);
    if (!artifacts.length) continue;
    gh(["run", "download", String(r.id), "--repo", repo, "--name", ARTIFACT, "--dir", dir], "downloading its signed files");
    console.log(`${ARTIFACT} from ${r.html_url} (${r.event} on ${r.head_branch}, ${r.head_sha})`);
    return r;
  }
  console.log(`${runs.length ? runs.map((r) => r.html_url).join(", ") : `No ${WORKFLOW} run for ${tag} at ${commit}`}: no ${ARTIFACT} yet`);
  return null;
}

/** Uploads what the release lacks; returns the names uploaded. Never replaces a file. */
function upload(repo, tag, release, dir, version, dryRun) {
  const have = new Map(release.assets.map((a) => [a.name, a]));
  const add = [];
  for (const n of assetNames(version)) {
    const a = have.get(n);
    const mine = sha256(path.join(dir, n));
    if (!a) {
      add.push(n);
      continue;
    }
    let theirs = a.digest?.startsWith("sha256:") ? a.digest.slice(7) : null;
    if (!theirs) {
      const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "mdm-attach-"));
      try {
        gh(["release", "download", tag, "--repo", repo, "--pattern", n, "--dir", tmp], `downloading ${n}`);
        theirs = sha256(path.join(tmp, n));
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true });
      }
    }
    if (theirs !== mine) throw new Error(`${n} is on the release with other contents (${theirs}, these ${mine}): not replaced`);
    console.log(`already there  ${n}`);
  }
  for (const n of add) console.log(`${dryRun ? "would upload" : "uploading"}  ${n}`);
  if (add.length && !dryRun) gh(["release", "upload", tag, "--repo", repo, ...add.map((n) => path.join(dir, n))], "uploading");
  return add;
}

function notice(message) {
  console.log(process.env.GITHUB_ACTIONS ? `::notice::${message}` : message);
}

function main(argv) {
  const option = (name, fallback) => {
    const v = argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined;
    return v === undefined || v.startsWith("--") ? fallback : v;
  };
  const expectCert = (option("--expect-cert", "") || RELEASE_CERT_SHA256).replaceAll(":", "").toLowerCase();
  const tag = option("--tag", null);

  if (argv.includes("--assets-from")) {
    const out = option("--out", null);
    if (!out) throw new Error("--assets-from needs --out <dir>");
    const version = makeAssets(path.resolve(option("--assets-from", "")), path.resolve(out));
    if (tag && tagVersion(tag) !== version) throw new Error(`the signed release is ${version}, the tag ${tag}`);
    checkAssets(path.resolve(out), version, expectCert);
    return;
  }

  const version = tagVersion(tag);
  if (!version) throw new Error(`usage: --tag vX.Y.Z (a release's tag, not ${tag ?? "none"}) with --dir <dir> or --find-run <commit>; or --assets-from <dir> --out <dir>`);
  const repo = option("--repo", process.env.GITHUB_REPOSITORY || "anefzaoui/misterdownloadmanager");
  const dryRun = argv.includes("--dry-run");
  let release = releaseOf(repo, tag);
  if (!release) {
    notice(`${tag} has no published release yet: release.yml's publish job attaches the Android files when it publishes it`);
    return;
  }
  let dir = option("--dir", null);
  let tmp = null;
  try {
    if (!dir) {
      const commit = option("--find-run", null);
      if (!commit) throw new Error("--tag needs --dir <dir> or --find-run <commit>");
      tmp = fs.mkdtempSync(path.join(os.tmpdir(), "mdm-attach-"));
      if (!filesOfRun(repo, tag, commit, tmp)) {
        notice(`the Android release of ${tag} isn't signed yet: android-release.yml's attach job attaches its files when it is`);
        return;
      }
      dir = tmp;
    }
    checkAssets(path.resolve(dir), version, expectCert);
    // Again, right before uploading: what the release has now.
    release = releaseOf(repo, tag);
    const added = upload(repo, tag, release, path.resolve(dir), version, dryRun);
    console.log(`${release.html_url}: ${added.length ? `${dryRun ? "would add" : "added"} ${added.length} files` : "had every Android file already"}`);
    if (added.length && !argv.includes("--no-pages") && !dryRun) {
      // The website's APK button links the latest release's APK once a build saw it there.
      gh(["workflow", "run", "pages.yml", "--repo", repo, "--ref", "main"], "rebuilding the website");
      console.log("started the website's rebuild (pages.yml)");
    }
  } finally {
    if (tmp) fs.rmSync(tmp, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(`attach-release: ${e.message}`);
    process.exit(1);
  }
}
