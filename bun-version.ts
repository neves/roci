const REFERENCE_VERSION = "3.98.0";

if (Bun.argv[2] === "--version" || Bun.argv[2] === "-v") {
  console.log(REFERENCE_VERSION);
} else {
  console.error("This benchmark supports only --version and -v");
  process.exitCode = 2;
}
