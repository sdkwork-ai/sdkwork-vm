import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dirname, "..");
const configPath = resolve(root, "etc", "sdkwork.cross-repository-pins.json");
const config = JSON.parse(readFileSync(configPath, "utf8"));

if (config.schemaVersion !== 1 || !config.repositories) {
  throw new Error(`Invalid cross-repository pin manifest: ${configPath}`);
}

const runGit = (repository, args) => {
  const result = spawnSync("git", ["-C", repository, ...args], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (result.status !== 0) {
    throw new Error(`${args.join(" ")} failed in ${repository}: ${result.stderr.trim()}`);
  }
  return result.stdout.trim();
};

for (const [name, pin] of Object.entries(config.repositories)) {
  const repository = resolve(root, pin.path);
  const commit = runGit(repository, ["rev-parse", "HEAD"]);
  if (commit !== pin.commit) {
    throw new Error(`${name} is ${commit}, expected pinned commit ${pin.commit}`);
  }
  const workingTree = runGit(repository, ["status", "--porcelain", "--untracked-files=all"]);
  if (workingTree.length > 0) {
    throw new Error(`${name} has uncommitted changes; pinned dependencies must be clean`);
  }
  const remotes = runGit(repository, ["remote", "-v"]);
  if (!remotes.includes(pin.remote)) {
    throw new Error(`${name} does not expose expected remote ${pin.remote}`);
  }
  console.log(`${name}: ${commit}`);
}
