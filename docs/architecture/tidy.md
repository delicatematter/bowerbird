# Tidy

This note says when a rule may delete media with nobody asked, and what it checks first. Read it before you change what a Tidy rule matches, when it deletes, or how room is made. Without it, the likely mistakes are a second limit, a rule that acts on plays it could not read, and a deletion that frees nothing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tidy-dark.svg">
  <img src="../diagrams/tidy-light.svg" alt="A Tidy rule matches Titles in the Library and puts them on its list. A person deletes from the list at any time. A rule that deletes by itself does so after its days on the list. A rule for low space does so after its days too, when a Download has no room. Both rules share one limit. Each deletion is checked once more, and one that no longer matches or frees nothing is kept. Then the Title and its files go.">
</picture>

## What a rule matches

### A Tidy rule is a Tag rule's conditions and five facts of the Library
**Chose:** `TidyRule` holds the same `TagCondition`s, over the same facts, and adds `arrived`, `size`, `last_watched`, `watched` and `watched_by`. A Tag rule that uses one of the five is refused.
**Over:** a rule language of its own; the five facts in Tag rules too.
**Because:** one form and one evaluator serve both. A Tag rule runs when a Title is looked up, when its size and plays say nothing yet.

### What is not known meets no condition
**Chose:** a Title no player holds has no `watched`, so "Never" does not match it. While the last `watch_sync` did not read every player (`plays_read`), a rule that tests plays matches nothing, and its list is kept as it was but not shown or acted on.
**Over:** reading silence as never watched.
**Because:** a player that is down would otherwise make the whole Library look unwatched. The list is kept, so an outage does not start the days again.

### Running shows are left alone
**Chose:** a show the source does not call ended is never matched.
**Over:** a condition each rule has to carry.
**Because:** deleting a show also ends its Want, so its next season would not come.
**Revisit if:** rules can delete seasons.

## When it deletes

### One limit for all rules
**Chose:** `tidy.limit_size` and `tidy.limit_titles` for each day or week, counted over the last such time from `tidy_deleted`. Rules that delete by themselves and rules for low space share it. With neither set, no rule deletes. What a person deletes does not count.
**Over:** a limit on each rule.
**Because:** the limit is there for a rule that is wrong, and the sum of many limits is no limit.

### The days start again when the rule changes
**Chose:** `tidy_listed` keeps, for each rule and Title, since when it is listed and what the rule then said. A row of an older wording does not count.
**Because:** a person had those days to look at the list of the rule as it was, not as it is.

### Everything is checked again in the deletion's transaction
**Chose:** the Task checks the rule, the days, the limit and running Jobs in the transaction that removes the Title. The disk is read just before it.
**Because:** a Task waits in a queue, and a person can press Keep meanwhile.

### Only what frees space
**Chose:** a rule does not delete a Title whose file has a second name on disk, as a seeding Download has. It stays on the list and says so. A person may still delete it.
**Because:** the deletion would cost the Title and free nothing.

## Making room

### One function ranks
**Chose:** `rank_for_room` orders by size times the months unused, for Make room and for the rules for low space alike. Ratings play no part. `pick_for_room` takes from the top until the need is met, then drops what is not needed.
**Over:** an order for each rule; the oldest first.
**Because:** a large file nobody opened for long is the cheapest loss, and one order is easy to explain.

### All or nothing
**Chose:** when the matches do not free enough, or the limit has no room, nothing is deleted, the Download waits and `media_path_full` is raised. Room is made once while Jobs wait. After that only the daily run or a save looks again.
**Over:** deleting what there is; trying at every look at the free space.
**Because:** half the room starts no Download. When making room did not start one, something else takes the space, and more deletions would feed it.

### Only for a Title with no file
**Chose:** an upgrade never makes room.
**Because:** it would delete one Title for a better copy of another.
