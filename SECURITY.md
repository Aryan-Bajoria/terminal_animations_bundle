# Security Policy

## Scope

Both `christmas-bundle` and `engineering-bundle` are zero-dependency Python 3.10+ CLI applications that render ANSI escape sequences locally to standard output and do not open network sockets, spawn background daemons, or write user state files.

Security considerations relevant to this project include:

- Terminal escape sequence handling (preventing unintended OSC/DCS/title injection or leaving raw `termios`/alt-screen state un-restored on exit)
- Packaging integrity (`pyproject.toml` and `PKGBUILD` build scripts)

## Supported Versions

| Version | Supported |
| :--- | :--- |
| `0.1.x` (`main`) | Yes |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities. Instead, use GitHub's **Private Vulnerability Reporting** ("Report a vulnerability" under the repository's **Security** tab) or contact the maintainer privately with:

1. A description of the issue and affected bundle/file
2. Steps to reproduce (including terminal emulator, OS, and Python version)
3. Suggested remediation, if any

Reports will be acknowledged and addressed as promptly as possible.
