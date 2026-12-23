### History

- `--stop-at-feature` no longer marks a body of the finished shape as made by no feature when a kept step's stored result holds that body, as in files whose stored results are changes from one another.
- A stored result that cannot be read no longer refuses every cut. That result and those built on it are dropped; the cut is refused only if a kept step reads one of them.
