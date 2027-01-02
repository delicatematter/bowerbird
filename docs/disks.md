# Media disks

How to set up the disks that hold your media on Linux, so that one can be missing, unplugged or unmounted while Bowerbird runs. `1000` is the user and group that own your media.

## Name the folder that holds the disks

Mount each disk in a folder of its own under `/mnt`, and give Bowerbird `/mnt`. A disk you name by itself, such as `BindPaths=/mnt/disk1` or `/mnt/disk1:/mnt/disk1:rslave`, stays in use after you unmount it, until Bowerbird restarts.

## fstab

Each disk needs `nofail`. Without it, a missing disk stops the boot: no SSH and no Bowerbird.

```
LABEL=disk1 /mnt/disk1 ext4 defaults,nofail 0 2
```

A network share does not need it.

After you plug a disk back in, run `sudo mount -a`, then press Scan on the Library page. Bowerbird also scans every 6 hours.

## A new disk

Run these in this order:

```sh
sudo mkdir /mnt/disk1
sudo mount /mnt/disk1
sudo chown 1000:1000 /mnt/disk1
```

The empty folder under the disk then stays root's. If your media user can write to it, a film for a new disk that is not mounted lands on the system disk. If the folder is your media user's already, lock it while the disk is unmounted:

```sh
sudo chattr +i /mnt/disk1
```

## Disks the desktop mounts

These are outside `/mnt`, and Bowerbird can only read them after a restart. Add the line for your system to the drop-in, `sudo systemctl edit bowerbird`, then run `sudo systemctl restart bowerbird`:

```ini
# Debian and Ubuntu
BindPaths=/media
# Fedora and RHEL. With the -, Bowerbird also starts when the folder is not there.
BindPaths=-/run/media
```

## mergerfs

When one disk of a pool is missing, the pool still reads, and Bowerbird marks the files on that disk as gone. Name every disk of the pool in its fstab line, then run `sudo systemctl daemon-reload`. The pool is then unmounted with any of its disks:

```
/mnt/disk1:/mnt/disk2 /mnt/pool fuse.mergerfs defaults,nofail,x-systemd.requires-mounts-for=/mnt/disk1,x-systemd.requires-mounts-for=/mnt/disk2 0 0
```

Bowerbird then shows "Media path not loaded" and marks nothing as gone. After you plug the disk back in, run `sudo systemctl start mnt-pool.mount`, which mounts the disk and the pool.
