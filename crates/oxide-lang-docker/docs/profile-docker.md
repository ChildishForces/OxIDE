---
id: profile-docker
title: Docker
group: Languages
order: 96
summary: Docker in the Services window: the connection, containers (start, stop, logs, files, processes, a terminal), images (pull, create a container, layers), networks, volumes, cleaning up, and Docker's settings.
icon: x.dockerfile
---
OxIDE works with Docker in two parts. The Dockerfile language is always on: highlighting, structure and the Docker language server for `Dockerfile`s and `Containerfile`s. Docker's tooling turns on in every project once the `docker` CLI is installed (Docker Desktop, OrbStack, Colima, or Docker Engine). It doesn't depend on the project, because your Docker connection belongs to the machine. Docker then appears in the [Services tool window](doc:tool-windows#services) ({{action:toolwindow.services}}).

## The Docker node

The top node is your Docker connection. It shows the context it uses and the Docker version, or why it can't connect (for example, when the daemon isn't running). OxIDE keeps trying, and the node fills in once Docker is up. Under it are four groups, each with a count:

- **Containers**: every container, running or not. A running one has a green dot and its status in green ("Up 3 hours"); a stopped one shows how it ended ("Exited (0) 2 days ago").
- **Images**: each tagged image as `repository:tag`, with its size. An untagged (dangling) image shows as `<none>` with its short id.
- **Networks** and **Volumes**: each with its driver.

The tree follows Docker as it changes. A container started from a terminal, an image pulled or a volume removed shows within a moment, without refreshing. **Refresh** on the toolbar lists everything again.

## Containers

Select a container to see its details as tabs on the right:

- **Log**: what the container printed, followed as it prints more (its last 2,000 lines to begin with).
- **Files**: a running container's files, a folder at a time (its path is in the first column's header). Double-click a folder (or press Enter) to go into it, `..` to go up, and a file to open a copy of it in an editor. Changes to the copy stay on your machine.
- **Processes**: what's running in it (`docker top`).
- **Environment Variables**, **Port Bindings** (each container port and where it's published on the host), **Volume Bindings** (what's mounted where, and whether it's read-only) and **Labels**.
- **Inspection**: everything `docker inspect` says, as JSON.

The toolbar and the right-click menu act on it:

- **Start**, **Stop** and **Restart**; **Pause** and **Unpause**.
- **Create Terminal**: a shell inside the running container, in a Terminal tab (bash if the container has it, else sh).
- **Delete…**: asks first; a running container is stopped and deleted.
- **Copy Container ID**.

## Images

Select an image for its **Layers** (each with its size and the instruction that made it), **Labels** and **Inspection**. An image offers:

- **Create Container…** (or double-click it): a container from it, started at once. You can give it a name, published ports (`8080:80`), environment variables (`KEY=value`), volume bindings (`/host/path:/container/path`, `:ro` for read-only) and a command, and choose to delete it when it stops.
- **Pull**: the image again from its registry, for a newer one under the same tag.
- **Delete…** and **Copy Image ID**.

**Pull Image…** on the Images node pulls a new image by name (`nginx`, `postgres:17`, `ghcr.io/owner/name:tag`). The Images node's **Pull** tab shows the pulls' output, and the status bar says when one is done.

## Cleaning up

Each group's right-click menu deletes what's unused, after asking:

- **Delete Stopped Containers…**
- **Delete Unused Images…**: the dangling ones, which have no tag and no container.
- **Delete Unused Networks…**
- **Delete Unused Volumes…**: the anonymous ones no container uses. Named volumes are kept.

## Networks and volumes

Select one for its **Labels** and its **Inspection**. Each has **Delete…**, which asks first, and a **Copy** item for its id or name. Docker's own networks (`bridge`, `host`, `none`) can't be deleted. Deleting an image that a container uses fails, and the status bar says why.

## Settings

**Settings ▸ Build, Execution, Deployment ▸ Docker**:

- **Docker executable**: the `docker` program. Leave it empty to use the one on your `PATH`, or where Docker Desktop, OrbStack or Homebrew installs it.
- **Context**: the Docker context to connect to, as `docker context ls` lists them. This can be the local daemon, or another machine's over SSH or TCP. Leave it empty to use the current context.

Changing either reconnects at once.
