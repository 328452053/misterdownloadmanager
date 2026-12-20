#!/usr/bin/env node
// The Android build's driver, the same on Windows, macOS, Linux and CI: finds the JDK, the SDK,
// the NDK and Gradle (toolchain.mjs), gives Gradle the versionCode git gives this commit, and
// runs it in android/.
//
//   node tools/android/build-android.mjs <gradle tasks and -P options...>
//       e.g. assembleFullDebug -Pmdm.abis=x86_64
//
//   node tools/android/build-android.mjs dev [--edition play|full] [--abi arm64-v8a]
//       [--install] [--device <adb serial>] [--out <dir>] [--cargo-profile android-dev]
//       [--daemon] [--fix] [-- <more Gradle options>]
//       A test build for a phone, as fast as it gets: one edition (play by default), one ABI
//       (arm64-v8a), libmdm.so with the android-dev profile (no whole-program optimisation,
//       incremental), the debug build type (signed with this computer's debug key, the app id
//       ending in .debug, so it installs beside a release). Copied to --out
//       (target/android-dev) as MisterDownloadManager-<version>-android-<edition>-<abi>-dev.apk;
//       --install puts it on the phone or emulator adb sees (--device picks one of several).
//
//   node tools/android/build-android.mjs release [--out <dir>] [--version-name 0.6.0]
//       [--abis arm64-v8a,armeabi-v7a,x86_64] [--unsigned] [--cargo-profile release]
//       [--native <dir>] [--fix] [-- <more Gradle options>]
//       The release: the Google Play edition's AAB and the full edition's one universal APK
//       (every ABI's libraries in it), signed with the key MDM_ANDROID_KEYSTORE_PROPS names
//       (--unsigned: CI's, no key), with release-name.txt, release-notes.txt and SHA256SUMS.txt, in --out
//       (target/android-release by default). Signed, each file's signature is checked, and all
//       must carry the same certificate. Unsigned, build-info.json says what it was built from
//       (tools/android/sign-release.mjs signs such a folder). --native takes each edition's
//       libmdm.so already built (<dir>/<edition>/<abi>/, as CI's per-ABI jobs leave them)
//       instead of building it.
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { preflight } from "./preflight.mjs";
import { writeReleaseMeta } from "./release-meta.mjs";
import { BUILD_INFO, checkSignatures, releasePackages, writeSums } from "./release-files.mjs";
import {
  ABIS,
  ANDROID,
  ROOT,
  apksignerCommand,
  buildEnv,
  buildTools,
  gitHead,
  gitVersionCode,
  gradleCommand,
  run,
  workspaceVersion,
} from "./toolchain.mjs";

const WIN = process.platform === "win32";

function gradle(tools, args) {
  const env = buildEnv(tools);
  console.log(`gradle ${args.join(" ")}\n  (JDK ${tools.jdk.major}, SDK ${tools.sdk.dir})`);
  const [cmd, a] = gradleCommand(tools.gradle, tools.jdk, args);
  const r = spawnSync(cmd, a, { cwd: ANDROID, stdio: "inherit", env });
  if (r.error) throw r.error;
  return r.status ?? 1;
}

/** argv's value for an option (--out <dir>), looked for before any `--` (Gradle's options). */
function option(argv, name, fallback) {
  const end = argv.includes("--") ? argv.indexOf("--") : argv.length;
  const i = argv.slice(0, end).indexOf(name);
  return i >= 0 && i + 1 < end ? argv[i + 1] : fallback;
}
const flag = (argv, name) => (argv.includes("--") ? argv.slice(0, argv.indexOf("--")) : argv).includes(name);
/** Anything after `--` goes to Gradle as it is (--max-workers=2, --offline...). */
const gradleExtra = (argv) => (argv.includes("--") ? argv.slice(argv.indexOf("--") + 1) : []);

const EDITIONS = ["full", "play"];
const cap = (s) => s[0].toUpperCase() + s.slice(1);

/**
 * --native <dir>: each edition's libmdm.so (and the libc++_shared.so beside it) already built,
 * as <dir>/<edition>/<abi>/, put where the Gradle build's own Rust step leaves them
 * (android/app/build/generated/rust/<edition>/<abi>/): every edition and ABI, or nothing.
 */
function takeNative(dir, abis) {
  const generated = path.join(ANDROID, "app", "build", "generated", "rust");
  const libs = ["libmdm.so", "libc++_shared.so"];
  for (const edition of EDITIONS) {
    for (const abi of abis) {
      for (const lib of libs) {
        const from = path.join(dir, edition, abi, lib);
        if (!fs.existsSync(from)) throw new Error(`--native: no ${from}`);
      }
    }
  }
  for (const edition of EDITIONS) {
    fs.rmSync(path.join(generated, edition), { recursive: true, force: true });
    for (const abi of abis) {
      const to = path.join(generated, edition, abi);
      fs.mkdirSync(to, { recursive: true });
      for (const lib of libs) fs.copyFileSync(path.join(dir, edition, abi, lib), path.join(to, lib));
      console.log(`native  ${edition} ${abi}: libmdm.so ${fs.statSync(path.join(to, "libmdm.so")).size} bytes`);
    }
  }
}

async function release(argv) {
  const unsigned = flag(argv, "--unsigned");
  const abis = option(argv, "--abis", Object.keys(ABIS).join(",")).split(",");
  for (const a of abis) if (!ABIS[a]) throw new Error(`unknown ABI ${a} (${Object.keys(ABIS).join(", ")})`);
  const versionName = option(argv, "--version-name", workspaceVersion());
  const out = path.resolve(option(argv, "--out", path.join(ROOT, "target", "android-release")));
  const cargoProfile = option(argv, "--cargo-profile", "release");
  const native = option(argv, "--native", null);

  const tools = await preflight({ release: !unsigned, fix: flag(argv, "--fix"), abis, rust: !native });
  if (!tools.ok) return 1;
  const versionCode = gitVersionCode();
  if (!versionCode) throw new Error("no versionCode: build from a git checkout");
  const commit = gitHead();
  console.log(`Release ${versionName} (${versionCode}), commit ${commit}, ${unsigned ? "unsigned" : "signed"}, ${abis.join(" ")}\n`);

  // No file of an earlier build may pass for this one's.
  const outputs = path.join(ANDROID, "app", "build", "outputs");
  for (const d of ["apk", "bundle"]) fs.rmSync(path.join(outputs, d), { recursive: true, force: true });
  if (native) takeNative(path.resolve(native), abis);

  // Two Gradle runs with the same version and options: the AAB, then the full edition's APK (one
  // APK with every ABI's libraries: android/app/build.gradle.kts splits nothing per ABI).
  for (const task of ["bundlePlayRelease", "assembleFullRelease"]) {
    const status = gradle(tools, [
      task,
      `-Pmdm.abis=${abis.join(",")}`,
      `-Pmdm.versionName=${versionName}`,
      `-Pmdm.versionCode=${versionCode}`,
      `-Pmdm.cargoProfile=${cargoProfile}`,
      ...(native ? ["-Pmdm.skipCargo=true"] : []),
      ...(unsigned ? [] : ["-Pmdm.requireSigning=true"]),
      "--no-daemon",
      "--console=plain",
      ...gradleExtra(argv),
    ]);
    if (status !== 0) return status;
  }

  fs.mkdirSync(out, { recursive: true });
  const picked = [];
  const apkDir = path.join(outputs, "apk", "full", "release");
  // The one APK Gradle left (app-full-release.apk, or ...-unsigned.apk without a key); more than
  // one would be a split this release doesn't publish.
  const apkOf = () => {
    const apks = fs.existsSync(apkDir) ? fs.readdirSync(apkDir).filter((f) => f.endsWith(".apk")) : [];
    if (apks.length !== 1) throw new Error(`${apkDir} holds ${apks.length} APKs (${apks.join(", ") || "none"}), not one`);
    return path.join(apkDir, apks[0]);
  };
  for (const p of releasePackages({ versionName, abis, unsigned })) {
    const from = p.kind === "aab" ? path.join(outputs, "bundle", "playRelease", "app-play-release.aab") : apkOf();
    if (!fs.existsSync(from)) throw new Error(`the build left no ${from}`);
    const to = path.join(out, p.name);
    fs.copyFileSync(from, to);
    picked.push(to);
  }

  if (!unsigned) {
    const bt = buildTools(tools.sdk.dir);
    const apksigner = bt && apksignerCommand(bt, tools.jdk);
    if (!apksigner) throw new Error("no apksigner (build-tools) to check the signatures");
    checkSignatures({ jdk: tools.jdk, apksigner }, picked);
  } else {
    // What it was built from, which the signing step (sign-release.mjs) checks before it signs.
    const gh = process.env.GITHUB_RUN_ID
      ? `${process.env.GITHUB_SERVER_URL}/${process.env.GITHUB_REPOSITORY}/actions/runs/${process.env.GITHUB_RUN_ID}`
      : null;
    const info = { commit, versionName, versionCode, abis, cargoProfile, native: native ? "prebuilt" : "built here", run: gh };
    fs.writeFileSync(path.join(out, BUILD_INFO), `${JSON.stringify(info, null, 2)}\n`);
  }

  writeReleaseMeta({ out, versionName, versionCode });
  const sums = writeSums(out);
  console.log(`\n${out}:\n${sums.map((s) => `  ${s}`).join("\n")}`);
  return 0;
}

/** The SDK's adb, and the device to install on: --device, else the only one attached. */
function adbTarget(sdk, wanted) {
  const adb = path.join(sdk.dir, "platform-tools", `adb${WIN ? ".exe" : ""}`);
  if (!fs.existsSync(adb)) throw new Error(`no adb at ${adb}: sdkmanager "platform-tools"`);
  if (wanted) return { adb, serial: wanted };
  const r = run(adb, ["devices"]);
  const devices = r.out
    .split(/\r?\n/)
    .slice(1)
    .map((l) => l.trim().split(/\s+/))
    .filter((p) => p[1] === "device")
    .map((p) => p[0]);
  if (devices.length !== 1) {
    throw new Error(
      `--install: ${devices.length} devices attached (${devices.join(", ") || "none"}): connect the phone with USB debugging on, or pick one with --device <serial>`,
    );
  }
  return { adb, serial: devices[0] };
}

/** `dev`: one edition, one ABI, the android-dev profile, the debug key (the top of this file). */
async function dev(argv) {
  const edition = option(argv, "--edition", "play");
  if (!EDITIONS.includes(edition)) throw new Error(`unknown edition ${edition} (${EDITIONS.join(", ")})`);
  const abi = option(argv, "--abi", "arm64-v8a");
  if (!ABIS[abi]) throw new Error(`unknown ABI ${abi} (${Object.keys(ABIS).join(", ")})`);
  const cargoProfile = option(argv, "--cargo-profile", "android-dev");
  const out = path.resolve(option(argv, "--out", path.join(ROOT, "target", "android-dev")));
  const tools = await preflight({ release: false, fix: flag(argv, "--fix"), abis: [abi] });
  if (!tools.ok) return 1;
  const versionName = workspaceVersion();
  const versionCode = gitVersionCode() ?? 1;
  const started = Date.now();
  const status = gradle(tools, [
    `assemble${cap(edition)}Debug`,
    `-Pmdm.abis=${abi}`,
    `-Pmdm.cargoProfile=${cargoProfile}`,
    `-Pmdm.versionCode=${versionCode}`,
    // A Gradle daemon stays in memory for hours after the build: only when asked for.
    flag(argv, "--daemon") ? "--daemon" : "--no-daemon",
    "--console=plain",
    ...gradleExtra(argv),
  ]);
  if (status !== 0) return status;
  const built = path.join(ANDROID, "app", "build", "outputs", "apk", edition, "debug", `app-${edition}-debug.apk`);
  if (!fs.existsSync(built)) throw new Error(`the build left no ${built}`);
  fs.mkdirSync(out, { recursive: true });
  const apk = path.join(out, `MisterDownloadManager-${versionName}-android-${edition}-${abi}-dev.apk`);
  fs.copyFileSync(built, apk);
  const secs = Math.round((Date.now() - started) / 1000);
  console.log(`\n${apk}`);
  console.log(`  ${(fs.statSync(apk).size / 1048576).toFixed(1)} MiB, ${versionName} (${versionCode}), the ${edition} edition for ${abi}, built in ${Math.floor(secs / 60)} min ${secs % 60} s`);
  console.log("  signed with this computer's debug key; it installs beside a release (its app id ends in .debug)");
  if (flag(argv, "--install")) {
    const { adb, serial } = adbTarget(tools.sdk, option(argv, "--device", null));
    console.log(`adb -s ${serial} install -r ${apk}`);
    const r = spawnSync(adb, ["-s", serial, "install", "-r", apk], { stdio: "inherit" });
    if (r.error) throw r.error;
    return r.status ?? 1;
  }
  return 0;
}

async function main() {
  const argv = process.argv.slice(2);
  if (!argv.length) {
    console.error("usage: node tools/android/build-android.mjs <gradle tasks...> | dev [options] | release [options]");
    return 2;
  }
  if (argv[0] === "release") return release(argv.slice(1));
  if (argv[0] === "dev") return dev(argv.slice(1));
  const tools = await preflight({ release: false, fix: argv.includes("--fix"), abis: abisOf(argv) });
  if (!tools.ok) return 1;
  const args = argv.filter((a) => a !== "--fix");
  const code = gitVersionCode();
  if (code && !args.some((a) => a.startsWith("-Pmdm.versionCode="))) args.push(`-Pmdm.versionCode=${code}`);
  return gradle(tools, args);
}

/** The ABIs a Gradle command line builds (-Pmdm.abis=...; arm64-v8a by default, as the build's). */
function abisOf(argv) {
  const p = argv.find((a) => a.startsWith("-Pmdm.abis="));
  return p ? p.slice("-Pmdm.abis=".length).split(",") : ["arm64-v8a"];
}

main().then(
  (code) => process.exit(code),
  (e) => {
    console.error(`build-android: ${e.message}`);
    process.exit(1);
  },
);
