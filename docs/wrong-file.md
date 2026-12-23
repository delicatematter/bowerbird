# The wrong file

This page exists so that no change lets a wrong film or episode replace a right one. It lists each way a wrong file can reach the library, the check that stops it, and what still gets through. Read it before you change how Bowerbird matches a Release, checks a download or replaces a file. It is for whoever writes that change, person or agent.

It covers the wrong video in the right place. Deleting or renaming the wrong path is [file safety](architecture/file-safety.md). The numbers in brackets are statements in [BEHAVIORS.md](../BEHAVIORS.md), which hold the exact rules and name their tests.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/wrong-file-dark.svg">
  <img src="diagrams/wrong-file-light.svg" alt="Four stages. Before download, a Release is refused for another title's id, a name that is not the title's, another year, or extras. After download, a video is refused when a film runs under half its listed time, when it is one disc of a set, is named as another episode, or has no audio but commentary. At replacement, a new file is refused when its length is over 40% off both the held file and the listed time. After a refusal the held file stays and the next Release is tried. A file that passes is placed, then the held file is deleted. Later scans raise a Warning and delete nothing.">
</picture>

## Why there are four stages

Each stage knows something the one before could not.

1. **Before download** there is only a name, a size and maybe an id. Refusing here costs nothing.
2. **After download** the video itself can be read. A name can lie; a running time and an audio track rarely do.
3. **At replacement** there is a file to compare with, and a file to lose. This is the last check before a delete.
4. **Later scans** find what is already in the library. They only warn, because a wrong guess here would delete a good file.

A refusal at stages 1 to 3 leaves the held file as it was, and the next Release is tried. The held file is deleted only after the new one is in place (8.5).

## An example

All names here are made up.

You hold *Nora Quill: Paper Harbor* (2018), a concert film of 60 minutes. A metadata source lists its Spanish title, by mistake, as "Quill and Lantern". That is the name of another 2018 film, which runs 95 minutes. A Tracker offers `Quill.and.Lantern.2018.1080p.BluRay.x264-GROUP`.

A program that compares names in every language, before it reads ids, takes this as a better copy of *Paper Harbor* and deletes the right file. Bowerbird refuses it whichever facts it has:

| If this is all it has to go on | It is refused because |
|---|---|
| The Tracker gives the id of *Quill and Lantern* | the id is another film's, and an id decides over a name (4.2) |
| The Tracker gives no id | a Spanish title does not name an English film, unless Spanish is a language you listed (4.2) |
| The Tracker gives the id of *Paper Harbor* by mistake | the name is still read beside the id, and it is none of the film's names (4.2) |
| Both the name and the id fit | 95 minutes is over 40% off the held 60 and the listed 60 (5.42) |

## What stops each case

| Wrong file | Stopped | By |
|---|---|---|
| Another film, with that film's id | before download | the id (4.2) |
| Another film, with this film's id | before download | the name (4.2) |
| A remake with its year in the name | before download | the year (4.2) |
| A remake with no year, when the Library has both films | before download | the name fits two films, so it is taken for neither (4.2) |
| Extras or a bonus disc, named so | before download | the name (4.53) |
| An OVA or a creditless opening, named so with no season and episode number | before download | the name (4.53) |
| An OVA inside a Release named as an episode | after download | the video's own name (5.4) |
| A sample or a trailer | after download | never taken as the film (5.4) |
| A film cut short | after download | under half the listed time (5.4) |
| One disc of a set | after download | the disc mark in its name, unless it runs three quarters of the listed time (5.17) |
| Another episode or show, named so | after download | the video's own name (5.4) |
| Only a commentary track, or no audio | after download | the audio tracks (5.40) |
| Sound only in languages you do not take | after download | the audio tracks (5.40) |
| A damaged or locked archive that may hold the video | after download | nothing can be placed (5.14) |
| No video at all, or one that cannot be read | after download | nothing can be placed (5.4) |
| A film of another length, over a held one | at replacement | over 40% off both times (5.42) |

A Release you pick yourself skips the audio checks, the 40% check and the check of its level (4.8). It never skips the check for another film.

## What still gets through

These are known and accepted. A check strict enough to stop them would refuse good files too.

- **A wrong film of about the right length**, when its name and id both fit. The same goes for one with no id whose name a metadata source lists, wrongly, as this film's title in a language that counts. Nothing left to read tells them apart.
- **A remake with no year in its name**, when the Library does not know the other film and the lengths are close. Some Trackers strip the year, so a missing one is not refused.
- **A first copy that is too long.** There is no held file to compare with, and long cuts exist. It is placed, and a film at half again its listed time or more gets a Warning (8.1).
- **A wrong episode under the right episode's name.** Episodes of a show run alike, so length proves nothing (5.4).
- **A special whose name does not say so in a word Bowerbird knows**, like `Harbor - 01 SP`. It reads as episode 1 of an anime (4.53).
- **A fake that loops a clip to the film's length.** It has the right name, the right length and sound.
- **A replacement when either running time cannot be read.** The 40% check then refuses nothing (5.42).

## Settings

Settings > Advanced > Matching lists the checks. The ones a person may want off have a switch there. The rest are always on (9.47).
