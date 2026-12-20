// What the Android build needs on this machine, found the same way by preflight.mjs and
// build-android.mjs: a JDK Gradle runs on, the Android SDK and the NDK the app names, Gradle
// itself, Rust with cargo-ndk, and on Windows the pieces the Linux CI has for free (CMake with
// Ninja for BoringSSL, a POSIX shell for 7-Zip's makefile). A fresh clone builds without
// JAVA_HOME juggling or a hand-written local.properties. No npm packages: Node's own modules.
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
export const ROOT = path.resolve(here, "../..");
export const ANDROID = path.join(ROOT, "android");
const WIN = process.platform === "win32";
const EXE = WIN ? ".exe" : "";

/** Gradle runs on JDK 17 to 24; the app is built with 21 (android/README.md). */
export const JDK_MIN = 17;
export const JDK_MAX = 24;

/** The Gradle the project is built with, and the SHA-256 services.gradle.org publishes for it. */
export const GRADLE = {
  version: "8.14.3",
  sha256: "bd71102213493060956ec229d946beee57158dbd89d0e62b91bca0fa2c5f3531",
};

/** Every ABI a release carries, and Rust's name for each. */
export const ABIS = {
  "arm64-v8a": "aarch64-linux-android",
  "armeabi-v7a": "armv7-linux-androideabi",
  x86_64: "x86_64-linux-android",
};

/** The cargo-ndk the build is made with (android/README.md, CI). */
export const CARGO_NDK_MAJOR = 4;

/**
 * Runs a program, never through a shell: Gradle and apksigner run through Java (gradleCommand,
 * apksignerCommand), and no batch file is run at all (Node would need cmd.exe for one).
 */
export function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { encoding: "utf8", ...opts });
  return { ok: !r.error && r.status === 0, out: `${r.stdout || ""}${r.stderr || ""}`.trim(), status: r.status };
}

/** The NDK version android/app/build.gradle.kts asks for. */
export function ndkVersion() {
  const gradle = fs.readFileSync(path.join(ANDROID, "app", "build.gradle.kts"), "utf8");
  const m = gradle.match(/ndkVersion\s*=\s*"([^"]+)"/);
  if (!m) throw new Error("ndkVersion isn't in android/app/build.gradle.kts");
  return m[1];
}

/** The workspace's version (Cargo.toml `[workspace.package]`). */
export function workspaceVersion() {
  const toml = fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8");
  const m = toml.match(/^\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/m);
  if (!m) throw new Error("no [workspace.package] version in Cargo.toml");
  return m[1];
}

/** 2026-01-01T00:00:00Z, the versionCode's zero (android/app/build.gradle.kts says why). */
const VERSION_EPOCH = 1_767_225_600;

/** The versionCode of the commit checked out: minutes from VERSION_EPOCH to its committer time. */
export function gitVersionCode() {
  const r = run("git", ["-C", ROOT, "log", "-1", "--format=%ct", "HEAD"]);
  const t = Number.parseInt(r.out, 10);
  if (!r.ok || !Number.isFinite(t)) return null;
  return Math.floor((t - VERSION_EPOCH) / 60);
}

export function gitHead() {
  const r = run("git", ["-C", ROOT, "rev-parse", "HEAD"]);
  return r.ok ? r.out : null;
}

function javaMajor(java) {
  const r = run(java, ["-version"]);
  const m = r.out.match(/version "(\d+)(?:\.(\d+))?/);
  if (!m) return null;
  // Java 8 says "1.8".
  return m[1] === "1" ? Number(m[2]) : Number(m[1]);
}

/** { home, major, label } of a JDK Gradle runs on, or null. */
export function resolveJdk() {
  const homes = [];
  if (process.env.JAVA_HOME) homes.push([process.env.JAVA_HOME, "JAVA_HOME"]);
  if (WIN) {
    for (const pf of [process.env.ProgramFiles, process.env["ProgramFiles(x86)"]].filter(Boolean)) {
      homes.push([path.join(pf, "Android", "Android Studio", "jbr"), "Android Studio's JBR"]);
    }
  } else if (process.platform === "darwin") {
    homes.push(["/Applications/Android Studio.app/Contents/jbr/Contents/Home", "Android Studio's JBR"]);
  } else {
    homes.push([path.join(os.homedir(), "android-studio", "jbr"), "Android Studio's JBR"]);
    homes.push(["/opt/android-studio/jbr", "Android Studio's JBR"]);
    for (const v of [21, 17]) homes.push([`/usr/lib/jvm/java-${v}-openjdk-amd64`, `OpenJDK ${v}`]);
  }
  for (const [home, label] of homes) {
    const java = path.join(home, "bin", `java${EXE}`);
    if (!fs.existsSync(java)) continue;
    const major = javaMajor(java);
    if (major >= JDK_MIN && major <= JDK_MAX) return { home, major, label };
  }
  return null;
}

function looksLikeSdk(dir) {
  return !!dir && ["platform-tools", "platforms", "cmdline-tools", "build-tools"].some((d) => fs.existsSync(path.join(dir, d)));
}

function sdkFromLocalProperties() {
  try {
    const txt = fs.readFileSync(path.join(ANDROID, "local.properties"), "utf8");
    const m = txt.match(/^\s*sdk\.dir\s*=\s*(.+)$/m);
    // Java properties escape `\` and `:`.
    return m ? m[1].trim().replace(/\\(.)/g, "$1") : null;
  } catch {
    return null;
  }
}

/** { dir, source } of the Android SDK: ANDROID_HOME, local.properties, then where its installer puts it. */
export function resolveSdk() {
  for (const [dir, source] of [
    [process.env.ANDROID_HOME, "ANDROID_HOME"],
    [process.env.ANDROID_SDK_ROOT, "ANDROID_SDK_ROOT"],
    [sdkFromLocalProperties(), "android/local.properties"],
  ]) {
    if (looksLikeSdk(dir)) return { dir, source };
  }
  const defaults = WIN
    ? [path.join(process.env.LOCALAPPDATA || "", "Android", "Sdk")]
    : process.platform === "darwin"
      ? [path.join(os.homedir(), "Library", "Android", "sdk")]
      : [path.join(os.homedir(), "Android", "Sdk"), path.join(os.homedir(), "Android", "sdk")];
  for (const dir of defaults) if (looksLikeSdk(dir)) return { dir, source: "its default folder" };
  return null;
}

/** Windows: a path's 8.3 form when it has a space (C:\Users\First Last), as some build tools split there. */
export function shortPath(p) {
  if (!WIN || !p.includes(" ") || !fs.existsSync(p)) return p;
  const r = spawnSync("cmd.exe", ["/d", "/s", "/c", `"for %I in ("${p}") do @echo %~sI"`], {
    encoding: "utf8",
    windowsVerbatimArguments: true,
  });
  const s = (r.stdout || "").trim();
  return r.status === 0 && s && !s.includes(" ") && fs.existsSync(s) ? s : p;
}

export function sdkmanager(sdk) {
  const bin = path.join(sdk, "cmdline-tools", "latest", "bin", WIN ? "sdkmanager.bat" : "sdkmanager");
  return fs.existsSync(bin) ? bin : null;
}

/** The newest build-tools folder (apksigner, zipalign). */
export function buildTools(sdk) {
  const dir = path.join(sdk, "build-tools");
  if (!fs.existsSync(dir)) return null;
  const versions = fs.readdirSync(dir).filter((v) => /^\d+\.\d+\.\d+/.test(v));
  versions.sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  return versions.length ? path.join(dir, versions.at(-1)) : null;
}

/** Windows: the SDK's newest CMake that has Ninja beside it (BoringSSL is built with them). */
export function sdkCmake(sdk) {
  const dir = path.join(sdk, "cmake");
  if (!fs.existsSync(dir)) return null;
  const versions = fs.readdirSync(dir).filter((v) => fs.existsSync(path.join(dir, v, "bin", `ninja${EXE}`)));
  versions.sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  return versions.length ? path.join(dir, versions.at(-1), "bin") : null;
}

/** Windows: Git's usr\bin (sh, rm, mkdir), for 7-Zip's makefile. */
export function posixBin() {
  if (!WIN) return null;
  const cands = [];
  if (process.env.MDM_ANDROID_POSIX_BIN) cands.push(process.env.MDM_ANDROID_POSIX_BIN);
  const exec = run("git", ["--exec-path"]);
  // <Git>\mingw64\libexec\git-core → <Git>\usr\bin
  if (exec.ok) cands.push(path.resolve(exec.out, "..", "..", "..", "usr", "bin"));
  cands.push(path.join(process.env.ProgramFiles || "C:\\Program Files", "Git", "usr", "bin"));
  return cands.find((d) => fs.existsSync(path.join(d, "sh.exe"))) || null;
}

/** Gradle's own launcher jar in a Gradle installation (what bin/gradle runs). */
function gradleJar(home) {
  return path.join(home, "lib", `gradle-gradle-cli-main-${GRADLE.version}.jar`);
}

/** A Gradle installation's folder from its bin/gradle(.bat), if it is GRADLE.version. */
function gradleHome(bin) {
  if (!bin || !fs.existsSync(bin)) return null;
  const home = path.resolve(path.dirname(fs.realpathSync(bin)), "..");
  return fs.existsSync(gradleJar(home)) ? home : null;
}

/** Where a Gradle this script downloads is kept: beside Gradle's own downloads. */
function gradleCache() {
  return path.join(process.env.GRADLE_USER_HOME || path.join(os.homedir(), ".gradle"), "mdm", `gradle-${GRADLE.version}`);
}

/** The gradle (gradle.bat) PATH finds, without a shell. */
function gradleOnPath() {
  const name = WIN ? "gradle.bat" : "gradle";
  for (const dir of (process.env.PATH || process.env.Path || "").split(path.delimiter)) {
    if (dir && fs.existsSync(path.join(dir, name))) return path.join(dir, name);
  }
  return null;
}

/** { home, source } of Gradle GRADLE.version: MDM_GRADLE, PATH, or one downloaded before. */
export function resolveGradle() {
  const name = WIN ? "gradle.bat" : "gradle";
  for (const [bin, source] of [
    [process.env.MDM_GRADLE, "MDM_GRADLE"],
    [gradleOnPath(), "PATH"],
    [path.join(gradleCache(), `gradle-${GRADLE.version}`, "bin", name), gradleCache()],
  ]) {
    const home = gradleHome(bin);
    if (home) return { home, source };
  }
  return null;
}

/** [program, args] that run Gradle with this JDK: its launcher jar, as bin/gradle does, no shell. */
export function gradleCommand(gradle, jdk, args) {
  const java = path.join(jdk.home, "bin", `java${EXE}`);
  const agent = path.join(gradle.home, "lib", "agents", `gradle-instrumentation-agent-${GRADLE.version}.jar`);
  return [java, ["-Xmx64m", "-Xms64m", `-javaagent:${agent}`, "-Dorg.gradle.appname=gradle", "-jar", gradleJar(gradle.home), ...args]];
}

/** [program, args] that run the build-tools' apksigner with this JDK (its jar, no shell). */
export function apksignerCommand(tools, jdk) {
  const jar = path.join(tools, "lib", "apksigner.jar");
  if (!fs.existsSync(jar)) return null;
  return [path.join(jdk.home, "bin", `java${EXE}`), ["-jar", jar]];
}

/** Downloads Gradle GRADLE.version from services.gradle.org, checked against its pinned SHA-256. */
export async function downloadGradle() {
  const dir = gradleCache();
  fs.mkdirSync(dir, { recursive: true });
  const zip = path.join(dir, `gradle-${GRADLE.version}-bin.zip`);
  const url = `https://services.gradle.org/distributions/gradle-${GRADLE.version}-bin.zip`;
  console.log(`  downloading ${url}`);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  const data = Buffer.from(await res.arrayBuffer());
  const sum = crypto.createHash("sha256").update(data).digest("hex");
  if (sum !== GRADLE.sha256) throw new Error(`gradle-${GRADLE.version}-bin.zip: SHA-256 ${sum}, not the pinned ${GRADLE.sha256}`);
  fs.writeFileSync(zip, data);
  // Windows' own tar reads zips; elsewhere unzip.
  const r = WIN
    ? run(path.join(process.env.SystemRoot || "C:\\Windows", "System32", "tar.exe"), ["-xf", zip, "-C", dir])
    : run("unzip", ["-q", "-o", zip, "-d", dir]);
  if (!r.ok) throw new Error(`unpacking ${zip}: ${r.out}`);
  fs.rmSync(zip);
  return resolveGradle();
}

/** bundletool (an AAB's checks, and the APKs a device gets from it), pinned by its release's SHA-256. */
export const BUNDLETOOL = {
  version: "1.18.3",
  sha256: "a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29",
};

/** bundletool's jar: MDM_BUNDLETOOL, or downloaded once into ~/.gradle/mdm from its GitHub release. */
export async function resolveBundletool() {
  if (process.env.MDM_BUNDLETOOL && fs.existsSync(process.env.MDM_BUNDLETOOL)) return process.env.MDM_BUNDLETOOL;
  const dir = path.join(process.env.GRADLE_USER_HOME || path.join(os.homedir(), ".gradle"), "mdm");
  const jar = path.join(dir, `bundletool-all-${BUNDLETOOL.version}.jar`);
  const digest = (f) => crypto.createHash("sha256").update(fs.readFileSync(f)).digest("hex");
  if (fs.existsSync(jar) && digest(jar) === BUNDLETOOL.sha256) return jar;
  const url = `https://github.com/google/bundletool/releases/download/${BUNDLETOOL.version}/bundletool-all-${BUNDLETOOL.version}.jar`;
  console.log(`  downloading ${url}`);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  const data = Buffer.from(await res.arrayBuffer());
  const sum = crypto.createHash("sha256").update(data).digest("hex");
  if (sum !== BUNDLETOOL.sha256) throw new Error(`bundletool ${BUNDLETOOL.version}: SHA-256 ${sum}, not the pinned ${BUNDLETOOL.sha256}`);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(jar, data);
  return jar;
}

/** The Rust targets installed for the toolchain this repository pins. */
export function rustTargets() {
  const r = run("rustup", ["target", "list", "--installed"], { cwd: ROOT });
  return r.ok ? r.out.split(/\r?\n/).map((s) => s.trim()) : null;
}

export function cargoNdkVersion() {
  const r = run("cargo", ["ndk", "--version"], { cwd: ROOT });
  const m = r.ok && r.out.match(/(\d+)\.(\d+)\.(\d+)/);
  return m ? { text: m[0], major: Number(m[1]) } : null;
}

/** A .properties value as Java's Properties.load reads it (\: \= \\ \t \n \uXXXX). */
function unescapeProperty(v) {
  return v.replace(/\\(u[0-9a-fA-F]{4}|.)/g, (_, c) => {
    if (c.length === 5) return String.fromCharCode(Number.parseInt(c.slice(1), 16));
    return { t: "\t", n: "\n", r: "\r", f: "\f" }[c] ?? c;
  });
}

/** The release key's properties file (MDM_ANDROID_KEYSTORE_PROPS), checked without showing a secret. */
export function keystoreProps() {
  const file = process.env.MDM_ANDROID_KEYSTORE_PROPS;
  if (!file) return { error: "MDM_ANDROID_KEYSTORE_PROPS isn't set" };
  if (!fs.existsSync(file)) return { error: `MDM_ANDROID_KEYSTORE_PROPS names ${file}, which isn't there` };
  const props = {};
  for (const line of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    const m = line.match(/^\s*([A-Za-z]+)\s*[=:]\s*(.*?)\s*$/);
    if (m && !line.trim().startsWith("#")) props[m[1]] = unescapeProperty(m[2]);
  }
  const missing = ["storeFile", "storePassword", "keyAlias", "keyPassword"].filter((k) => !props[k]);
  if (missing.length) return { error: `${file} lacks ${missing.join(", ")}` };
  const store = path.resolve(path.dirname(file), props.storeFile);
  if (!fs.existsSync(store)) return { error: `the keystore ${store} (storeFile in ${file}) isn't there` };
  const outside = outsideTrackedFiles([file, store]);
  if (outside) return outside;
  return withPasswords({ file, store, alias: props.keyAlias }, props.storePassword, props.keyPassword);
}

/**
 * The release key from the environment instead of a properties file, as CI's signing job
 * (.github/workflows/android-release.yml) hands it over: MDM_ANDROID_KEYSTORE names the keystore
 * (a file the job writes under its RUNNER_TEMP and deletes), MDM_ANDROID_KEY_ALIAS its alias, and
 * MDM_ANDROID_STORE_PASSWORD and MDM_ANDROID_KEY_PASSWORD its passwords, which stay in the
 * environment: no file holds them. Checked without showing a secret.
 */
export function keystoreFromEnv() {
  const env = process.env;
  const names = ["MDM_ANDROID_KEYSTORE", "MDM_ANDROID_KEY_ALIAS", "MDM_ANDROID_STORE_PASSWORD", "MDM_ANDROID_KEY_PASSWORD"];
  const missing = names.filter((n) => !env[n]);
  if (missing.length) return { error: `${missing.join(", ")} ${missing.length > 1 ? "aren't" : "isn't"} set` };
  const store = path.resolve(env.MDM_ANDROID_KEYSTORE);
  if (!fs.existsSync(store)) return { error: `MDM_ANDROID_KEYSTORE names ${store}, which isn't there` };
  const outside = outsideTrackedFiles([store]);
  if (outside) return outside;
  return withPasswords({ file: null, store, alias: env.MDM_ANDROID_KEY_ALIAS }, env.MDM_ANDROID_STORE_PASSWORD, env.MDM_ANDROID_KEY_PASSWORD);
}

/** An error when one of the files is inside the repository and git doesn't ignore it, else null. */
function outsideTrackedFiles(files) {
  for (const f of files) {
    const rel = path.relative(ROOT, path.resolve(f));
    if (!rel.startsWith("..") && !path.isAbsolute(rel)) {
      const ignored = run("git", ["-C", ROOT, "check-ignore", "-q", rel]).ok;
      if (!ignored) return { error: `${f} is inside the repository and not ignored by git: move it out (android/RELEASING.md)` };
    }
  }
  return null;
}

/**
 * The passwords, for the signing step's programs only (sign-release.mjs hands them over in their
 * environment): not enumerable, so that no printing of the key shows them.
 */
function withPasswords(key, store, keyPassword) {
  Object.defineProperty(key, "passwords", { value: { store, key: keyPassword }, enumerable: false });
  return key;
}

/**
 * The environment Gradle runs in: the JDK, the SDK and NDK (in their short form on Windows),
 * cargo, and on Windows CMake with Ninja and Git's POSIX tools.
 */
export function buildEnv({ jdk, sdk }) {
  const env = { ...process.env };
  // One PATH: a shell such as Git Bash can hand over both `Path` and `PATH`, and Windows would
  // pick one of them for the child.
  const pathKeys = Object.keys(env).filter((k) => k.toUpperCase() === "PATH");
  const pathKey = pathKeys[0] || "PATH";
  if (pathKeys.length > 1) {
    env[pathKey] = pathKeys.map((k) => env[k]).join(path.delimiter);
    for (const k of pathKeys.slice(1)) delete env[k];
  }
  const prepend = [];
  if (jdk) {
    env.JAVA_HOME = jdk.home;
    prepend.push(path.join(jdk.home, "bin"));
  }
  const sdkDir = shortPath(sdk.dir);
  env.ANDROID_HOME = sdkDir;
  delete env.ANDROID_SDK_ROOT;
  const ndk = path.join(sdkDir, "ndk", ndkVersion());
  if (fs.existsSync(ndk)) {
    env.ANDROID_NDK_HOME = ndk;
    env.ANDROID_NDK_ROOT = ndk;
  }
  prepend.push(path.join(os.homedir(), ".cargo", "bin"));
  if (WIN) {
    const cmake = sdkCmake(sdkDir);
    if (cmake) {
      prepend.push(cmake);
      // A CMAKE already set (another CMake) is kept; Ninja comes from here either way.
      env.CMAKE ||= path.join(cmake, "cmake.exe");
      env.CMAKE_GENERATOR = "Ninja";
    }
    const posix = posixBin();
    if (posix) env.MDM_ANDROID_POSIX_BIN = posix;
  }
  env[pathKey] = [...prepend, env[pathKey]].join(path.delimiter);
  return env;
}
