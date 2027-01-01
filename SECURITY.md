# Security policy

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Please don't open a public issue for security problems.\
Instead, report them privately through
[GitHub's private vulnerability reporting](https://github.com/eladavron/rusty-dial/security/advisories/new).

Include what you found, how to reproduce it, and the impact you expect.
You should get a first response within a week.

## Scope

Rusty Dial runs as your user, without administrator rights.
It opens the dialpad's HID interface, injects keyboard and mouse input with `SendInput`,
and can launch programs you configure.
Issues that let another user or process abuse these abilities are in scope.
