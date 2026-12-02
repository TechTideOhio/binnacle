# GitHub Actions Pull Request Gate Guide

This guide provides copy-pasteable GitHub Actions workflows for gating pull requests with **Binnacle** and the 15-tool TideOS Eval Kit.

---

## 1. Fast PR Gate (Release Binary + Deterministic Assertions)

Use pre-compiled `binnacle` binaries verified against their `.sha256` checksum, compile or cache the standalone engines your repository uses, and publish a Markdown healthcheck summary directly to `$GITHUB_STEP_SUMMARY`:

```yaml
name: Binnacle Evaluation Gate

on:
  pull_request:
    branches: ["main"]

permissions:
  contents: read

jobs:
  eval-gate:
    name: TideOS Deterministic & Regression Gates
    runs-on: ubuntu-latest
    steps:
      - name: Checkout Repository
        uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683

      - name: Setup Rust Toolchain
        uses: dtolnay/rust-toolchain@683b588c487a69d01f6c6ddf40f036ff682cc2c8
        with:
          toolchain: stable

      - name: Cache Cargo Binaries
        uses: actions/cache@5a3ec84eff668545956fd18022155c47e93e2684
        with:
          path: |
            ~/.cargo/bin
            ~/.cargo/registry/index
            ~/.cargo/registry/cache
            ~/.cargo/git/db
          key: ${{ runner.os }}-tideos-eval-${{ hashFiles('**/Cargo.lock') }}

      - name: Install Binnacle & Required Engines
        run: |
          curl -fsSL https://raw.githubusercontent.com/TechTideOhio/binnacle/main/install.sh -o install.sh
          bash install.sh
          echo "$HOME/.local/bin" >> "$GITHUB_PATH"
          # Install the standalone TideOS engines required by your PR gate
          cargo install --git https://github.com/TechTideOhio/assay --locked
          cargo install --git https://github.com/TechTideOhio/keel --locked
          cargo install --git https://github.com/TechTideOhio/weir --locked

      - name: Step 4 - Deterministic Repository Hygiene (assay)
        run: binnacle run assay repo .

      - name: Step 6 - Agent Trajectory Efficiency Gate (keel)
        run: |
          PASSED="$(binnacle run --pointer /passed keel check --suite evals/trajectories.toml --root .)"
          echo "Trajectory gate passed: ${PASSED}"

      - name: Step 12 - Non-Compensatory PR Regression Gate (weir)
        run: |
          binnacle run weir gate \
            --spec evals/weir.toml \
            --baseline evals/baseline.jsonl \
            --candidate evals/candidate.jsonl

      - name: Publish Binnacle Health Summary
        if: always()
        run: |
          {
            echo "## Binnacle Evaluator Health"
            echo ""
            binnacle doctor --format markdown
          } >> "$GITHUB_STEP_SUMMARY"
```

---

## 2. Monorepo / Sibling Checkout Workflow (`binnacle doctor --build`)

If your repository checks out sibling TideOS tool crates under `Tools/`, `binnacle doctor --build` automatically compiles any missing release binaries fail-closed before executing gates:

```yaml
      - name: Build Missing Sibling Engines & Verify Health
        run: |
          cargo install --git https://github.com/TechTideOhio/binnacle --locked
          binnacle doctor --root Tools --build --format table
```

---

## 3. Extracting Envelope Fields Without `jq`

In CI shell steps, use `--pointer <rfc6901-json-pointer>` before the tool name to inspect specific fields while preserving `binnacle`'s fail-closed exit code (`0` when `passed == true`, `1` when the engine fails, `2` on usage or missing-pointer errors):

```bash
# Print only true/false and fail the step if the gate failed
binnacle run --pointer /passed assay repo .

# Capture raw tool stdout for GitHub step summaries
binnacle run --pointer /stdout weir gate --spec evals/weir.toml >> "$GITHUB_STEP_SUMMARY"
```

---

## 4. Surfacing Engine Health in GitHub Code Scanning (SARIF)

`binnacle doctor --format sarif` emits a [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) document. Each missing or unresponsive engine becomes one `error`-level result with rule id `binnacle/<tool>`; a fully healthy stack produces an empty `results` array. Exit codes are unchanged (`0` healthy, `1` unhealthy), so the document is still printed when the gate fails.

Because the doctor step fails the job when an engine is unhealthy, the upload step must use `if: always()`:

```yaml
    permissions:
      security-events: write   # required to upload SARIF
    steps:
      - name: Binnacle Healthcheck (SARIF)
        run: binnacle doctor --format sarif > binnacle.sarif

      - name: Upload SARIF to Code Scanning
        if: always()
        uses: github/codeql-action/upload-sarif@v3
        with:
          sarif_file: binnacle.sarif
```

> **Note**: SARIF results must carry a location, but an engine that is not installed has no source file, so findings are anchored to the repository `README.md`. `binnacle table --format sarif` is rejected with exit code `2`, because the step table lists tools rather than reporting findings.
