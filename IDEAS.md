# Ideas

These are ideas for later. They are not commitments, and Bowerbird does none of this today.
What Bowerbird does is in [BEHAVIORS.md](BEHAVIORS.md).

## Scheduled library grooming

A schedule you set up that removes Titles and their files when they match your criteria. A cap limits how much one run can remove.

For example:

- A show with the Tag "talk show" goes a month after its last play.
- A film at 1080p or below goes once nobody has played it for two years, unless its Tags include "archival".

It would use the watch data Bowerbird already syncs from Jellyfin and Plex, and the Tags it already has.

## Triggers

An action that runs when something happens, beside the Schedules that run on a clock.

For example:

- Once a file is placed, run a program that strips its audio tracks down to the original language and English.
- When a Release arrives, tell a webhook of yours, which could post the news to a group chat.
