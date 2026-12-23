#!/usr/bin/env python3
"""A fix merged into a release branch must not be missing from main, or the next minor release brings the fault back.

    scripts/check-release-line.py --pull N [--repo OWNER/NAME]
    scripts/check-release-line.py --body FILE [--repo OWNER/NAME]

The description of every pull request into a release-* branch says where main stands, in a line of its own:

    On main: #1234                      an open or merged pull request into main (several may be named), or, until
                                        there is one, an open issue that blocks the next release (label *-blocker)
    Not needed on main: <reason>        main can't have the fault, or the change belongs to this release only

--pull reads the pull request from GitHub, so running the check again sees an edited description; pull requests into
other branches pass. --body checks a description before the pull request is opened. Set GITHUB_TOKEN to raise GitHub's
request limit.
"""

import argparse
import json
import os
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

ON_MAIN = re.compile(r"^On main:[ \t]*(\S.*)$", re.M)
NOT_NEEDED = re.compile(r"^Not needed on main:[ \t]*(\S.*)$", re.M)
NUMBER = re.compile(r"(?<![\w/])#(\d+)\b")
COMMENT = re.compile(r"<!--.*?-->", re.S)
HOW = "Add a line `On main: #<number>` or `Not needed on main: <reason>` to the description, then run this job again."


def fetch(repo, number, kind="pulls"):
    """The pull request (or issue) as GitHub returns it, or None when there is none with this number."""
    request = urllib.request.Request(f"https://api.github.com/repos/{repo}/{kind}/{number}",
                                     headers={"Accept": "application/vnd.github+json"})
    token = os.environ.get("GITHUB_TOKEN")
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def lookup_on_github(repo, number):
    return fetch(repo, number) or fetch(repo, number, "issues")


def counterpart_problem(number, pull):
    """None when the named pull request or issue brings the fix to main, else what is wrong with it."""
    if pull is None:
        return f"#{number} is not a pull request or an issue"
    if "base" not in pull:
        blocks = any(label["name"].endswith("-blocker") for label in pull["labels"])
        if pull["state"] == "open" and blocks:
            return None
        return f"#{number} is an issue; name the pull request into main, or an open issue with a -blocker label"
    base = pull["base"]["ref"]
    if base != "main":
        return f"#{number} goes into {base}, not main"
    if pull["state"] == "closed" and not pull.get("merged_at"):
        return f"#{number} was closed without merging"
    return None


def problems(body, lookup):
    """What is missing from a release-line description; empty when it says where main stands."""
    text = COMMENT.sub("", (body or "").replace("\r\n", "\n"))
    named = ON_MAIN.findall(text)
    if not named:
        return [] if NOT_NEEDED.search(text) else ["The description doesn't say whether main has this fix."]
    found = []
    for line in named:
        numbers = NUMBER.findall(line)
        if not numbers:
            found.append(f"`On main: {line.strip()}` names no pull request or issue")
        found += filter(None, (counterpart_problem(n, lookup(int(n))) for n in numbers))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--pull", type=int)
    source.add_argument("--body", type=Path)
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", "dutchman-cad/dutchman"))
    args = parser.parse_args()
    try:
        if args.body:
            body = args.body.read_text()
        else:
            pull = fetch(args.repo, args.pull)
            if pull is None:
                print(f"#{args.pull} is not a pull request in {args.repo}.", file=sys.stderr)
                return 1
            base = pull["base"]["ref"]
            if not base.startswith("release-"):
                print(f"#{args.pull} goes into {base}, so there is nothing to check.")
                return 0
            body = pull["body"]
        found = problems(body, lambda number: lookup_on_github(args.repo, number))
    except (urllib.error.URLError, TimeoutError) as error:
        print(f"GitHub could not be asked ({error}). Run this job again.", file=sys.stderr)
        return 1
    if found:
        print("\n".join(found), file=sys.stderr)
        print(HOW, file=sys.stderr)
        return 1
    print("The description says where main stands.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
