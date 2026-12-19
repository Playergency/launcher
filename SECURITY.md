# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem. Write to **contact@playergency.com** with what you found,
how to reproduce it and which version it affects. You can expect an answer within a few days; a fix is released as
soon as it is ready and the report is credited if you wish.

If GitHub's private vulnerability reporting is enabled for this repository, you can use it instead.

## Supported versions

Only the latest release receives security fixes.

## What matters most here

The launcher handles Microsoft account sign-in tokens and downloads files that it then runs. Reports about these are
the most valuable:

- a sign-in token or account secret written to a log, a crash report, an instance folder or the network;
- a downloaded file used without the hash check, or a download over an insecure connection;
- the launcher update or its signature check accepting something it should refuse;
- a way to start the game without a verified sign-in.
