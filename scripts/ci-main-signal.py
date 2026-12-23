#!/usr/bin/env python3
"""Maintain one issue for failing checks on main."""
import json
import os
import re
import subprocess

MARKER = "<!-- dutchman-main-ci -->"
# Jobs a push to main runs only when it needs them. ci-result checks that each skip was right.
SKIPPABLE = ("test-arm-again", "docker", "fmt", "release-notes", "clippy", "docs", "plugin-size",
             "plugin-host")


def api(path, payload=None, paginate=False):
    command = ["gh", "api", path]
    if paginate:
        command += ["--paginate", "--slurp"]
    if payload is not None:
        command += ["--method", "POST" if path.endswith("/issues") else "PATCH", "--input", "-"]
    return json.loads(subprocess.check_output(
        command, input=json.dumps(payload).encode() if payload is not None else None,
    ))


def failed_systems(repo, run_id, request):
    """The systems whose test leg failed; the matrix job's own result does not name them."""
    pages = request(f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100", paginate=True)
    return sorted({job["name"] for page in pages for job in page["jobs"]
                   if job["name"].startswith("test (")
                   and job["conclusion"] in ("failure", "timed_out")})


def merged_since_green(repo, sha, runs, request):
    """Pull requests merged after the last main commit whose CI passed, newest first."""
    green = max((run for run in runs if run.get("conclusion") == "success"),
                key=lambda run: int(run["id"]), default=None)
    if not green:
        return []
    compared = request(f"repos/{repo}/compare/{green['head_sha']}...{sha}")
    numbers = [re.search(r"\(#(\d+)\)$", commit["commit"]["message"].split("\n", 1)[0])
               for commit in compared.get("commits", [])]
    return [int(number[1]) for number in reversed(numbers) if number]


def details(repo, sha, run_id, runs, request):
    """Extra lines for the issue. The issue matters more than them, so a failed read adds none."""
    lines = ""
    try:
        systems = failed_systems(repo, run_id, request)
        if systems:
            lines += "\n\nFailed test runs: " + ", ".join(systems)
        merged = merged_since_green(repo, sha, runs, request)
        if merged:
            lines += "\n\nMerged since the last passing commit: " + ", ".join(
                f"#{number}" for number in merged[:30])
    except (subprocess.CalledProcessError, KeyError, ValueError) as error:
        print(f"::warning::could not read the failure's details: {error}")
    return lines


def update(results, repo, sha, run_id, request=api):
    main_runs = request(
        f"repos/{repo}/actions/workflows/ci.yml/runs?branch=main&event=push&status=completed",
        paginate=True,
    )
    if any(int(run["id"]) > int(run_id) and run.get("conclusion") != "cancelled"
           for page in main_runs for run in page["workflow_runs"]):
        return  # A newer main run that finished already supplies the current result. One that a newer
        # commit replaced while it waited has none.
    again = json.loads(results.get("changes", {}).get("outputs", {}).get("queue_passed") or "[]")
    failed = sorted(job for job, value in results.items()
                    if value["result"] != "success"
                    and not (job in again and value["result"] == "skipped")
                    and not (job in SKIPPABLE and value["result"] == "skipped")
                    and not (job == "test-arm" and value["result"] in ("failure", "cancelled")
                             and results["test-arm-again"]["result"] == "success"))
    pages = request(f"repos/{repo}/issues?state=all&per_page=100", paginate=True)
    matches = [issue for page in pages for issue in page
               if "pull_request" not in issue and MARKER in (issue.get("body") or "")]
    issue = max(matches, key=lambda x: x["number"], default=None)
    if issue:
        previous = re.search(r"<!-- run-id: (\d+) -->", issue.get("body") or "")
        if previous and int(previous[1]) > int(run_id):
            return  # An older main run must not overwrite a newer result.
    body = (f"{MARKER}\n<!-- run-id: {run_id} -->\n"
            f"Commit: `{sha}`\n\n[CI run](https://github.com/{repo}/actions/runs/{run_id})\n\n"
            + ("Failing checks: " + ", ".join(failed) if failed else "All main CI checks passed."))
    if failed:
        runs = [run for page in main_runs for run in page["workflow_runs"]]
        body += details(repo, sha, run_id, runs, request)
    if failed:
        title = f"main CI: {failed[0]} failing since {sha}"
        if issue:
            request(f"repos/{repo}/issues/{issue['number']}", {
                "state": "open", "body": body,
                "title": issue["title"] if issue["state"] == "open" and issue["title"].startswith(
                    f"main CI: {failed[0]} failing since ") else title,
            })
        else:
            request(f"repos/{repo}/issues", {"title": title, "body": body})
    elif issue and issue["state"] == "open":
        request(f"repos/{repo}/issues/{issue['number']}", {"state": "closed", "body": body})


if __name__ == "__main__":
    update(json.loads(os.environ["RESULTS"]), os.environ["GITHUB_REPOSITORY"],
           os.environ["GITHUB_SHA"], os.environ["GITHUB_RUN_ID"])
