---
id: profile-docker
title: Docker
group: Languages
order: 96
summary: Docker in the Services window: the connection, containers (start, stop, logs, a terminal), images, networks and volumes, and Docker's settings.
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
- **Environment Variables**, **Port Bindings** (each container port and where it's published on the host), **Volume Bindings** (what's mounted where, and whether it's read-only) and **Labels**.
- **Inspection**: everything `docker inspect` says, as JSON.

The toolbar and the right-click menu act on it:

- **Start**, **Stop** and **Restart**; **Pause** and **Unpause**.
- **Create Terminal**: a shell inside the running container, in a Terminal tab (bash if the container has it, else sh).
- **Delete…**: asks first; a running container is stopped and deleted.
- **Copy Container ID**.

## Images, networks and volumes

Select one for its **Labels** (images) and its **Inspection**. Each has **Delete…**, which asks first, and a **Copy** item for its id or name. Docker's own networks (`bridge`, `host`, `none`) can't be deleted. Deleting an image that a container uses fails, and the status bar says why.

## Settings

**Settings ▸ Build, Execution, Deployment ▸ Docker**:

- **Docker executable**: the `docker` program. Leave it empty to use the one on your `PATH`, or where Docker Desktop, OrbStack or Homebrew installs it.
- **Context**: the Docker context to connect to, as `docker context ls` lists them. This can be the local daemon, or another machine's over SSH or TCP. Leave it empty to use the current context.

Changing either reconnects at once.
