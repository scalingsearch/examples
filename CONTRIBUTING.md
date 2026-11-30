<!--
SPDX-License-Identifier: Apache-2.0
Copyright (C) 2026 scalingsearch
-->

# Contributing

Thanks for helping improve the code examples for *Scaling Search and Retrieval
for Contextual AI*. Bug fixes, clearer code, benchmark results from other
hardware, and corrections are all welcome.

## Developer Certificate of Origin (DCO)

Every commit must be signed off. A sign-off certifies that you wrote the change
or otherwise have the right to submit it under this project's license, as
described in the [Developer Certificate of Origin](https://developercertificate.org/).

Sign off by adding `-s` when you commit:

```sh
git commit -s -m "ch01: fix off-by-one in postings intersection"
```

That appends a trailer matching your Git author name and email:

```text
Signed-off-by: Jane Doe <jane@example.com>
```

A check runs on every pull request and fails if any commit is missing a
sign-off that matches its author. To fix an existing branch:

```sh
git commit --amend --no-edit -s        # the most recent commit only
git rebase --signoff main              # every commit since main
git push --force-with-lease
```

## Pull requests

- Keep each example self-contained in its chapter directory (`chNN-slug/`).
- Run the example's tests before opening a pull request (for Rust examples,
  `cargo test --release`).
- If you change benchmark code, re-run the benchmark and say what hardware you
  used. Don't overwrite the reference results in `results/` unless the change
  is meant to update them.
- Start every new source file with the license header:

  ```text
  SPDX-License-Identifier: Apache-2.0
  Copyright (C) 2026 scalingsearch
  ```

## License

By contributing, you agree that your contributions are licensed under the
[Apache License 2.0](LICENSE).
