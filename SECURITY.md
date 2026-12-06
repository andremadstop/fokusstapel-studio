# Security

## Reporting a vulnerability

Please do not report security problems in public issues. Use GitHub's private vulnerability reporting instead: open the **Security** tab of this repository and choose **Report a vulnerability**. Only the maintainer can see the report.

Helpful details: affected version or commit, steps to reproduce (for example a crafted image file), and the impact you expect. You will get an answer as soon as possible; fixes are released as a new version and noted in the [CHANGELOG](CHANGELOG.md).

## Supported versions

Only the latest release receives fixes.

## Scope

fokusstapel-studio reads image files (RAW, TIFF, JPEG, PNG) and writes results next to them. Relevant are, for example, crashes or excessive memory use from crafted input files, and files written outside the working or target folder.
