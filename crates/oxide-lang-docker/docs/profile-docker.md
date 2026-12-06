---
id: profile-docker
title: Docker
group: Languages
order: 96
summary: Docker in the Services window (containers, Compose projects, images, networks, volumes, registries), its run configurations (Docker Compose, Dockerfile, Docker Image), and Docker's settings.
icon: x.dockerfile
---
OxIDE works with Docker in two parts. The Dockerfile language is always on: highlighting, structure and the Docker language server for `Dockerfile`s and `Containerfile`s. Docker's tooling turns on in every project once the `docker` CLI is installed (Docker Desktop, OrbStack, Colima, or Docker Engine). It doesn't depend on the project, because your Docker connection belongs to the machine. Docker then appears in the [Services tool window](doc:tool-windows#services) ({{action:toolwindow.services}}).

## Dockerfiles

`Dockerfile` and `Containerfile`, names that start with them (`Dockerfile.dev`, `Containerfile.prod`), and files ending `.dockerfile` or `.containerfile` open as Dockerfiles.

- **Highlighting** of instructions, their flags and arguments, variables (`$VAR`, `${VAR}`), strings and comments. The commands of `RUN` instructions and their heredocs are highlighted as shell, and a `COPY` heredoc as the file it writes (JSON, YAML, TOML or XML) when its name says which.
- **Structure:** each `FROM` stage is listed (by its `AS` name when it has one) in the Structure tool window, **File Structure** ({{action:ide.fileStructure}}) and the breadcrumbs.
- **Comments:** {{action:editor.commentWithLineComment}} comments a line with `#`.
- **Code insight** from the Docker language server (`docker-langserver`, from the `dockerfile-language-server-nodejs` package, started with `npx` when it isn't installed): completion of instructions and their flags, documentation on hover, and checks as you type, such as an instruction without its arguments, a misspelled instruction, or a `FROM` that isn't first.

## The Docker node

The top node is your Docker connection. It shows the context it uses and the Docker version. When OxIDE can't connect, it shows why in a word, such as **Not running** or **Not installed**. Select the node to see what to do, Docker's own error, and two buttons: **Try Again** and **Docker Settings…**. OxIDE keeps trying by itself too, and the node fills in once Docker is up. Under it are four groups, each with a count:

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

## Compose projects

A Compose project's containers are grouped under a node of their own in **Containers**, named after the project, with how many there are and how many are running. Containers that aren't in a project come after the projects. Select a project for:

- **Log**: all its services' logs together, each line led by its service.
- **Compose**: its Compose files, its folder and each service's container.

A project offers **Up** (`docker compose up -d`), **Stop**, **Restart**, **Down…** (stops and deletes its containers and networks, after asking; its volumes are kept) and **Open Compose File**. They use the project's own Compose files and folder, as the containers' labels record them.

## Images

Select an image for its **Layers** (each with its size and the instruction that made it), **Labels** and **Inspection**. An image offers:

- **Create Container…** (or double-click it): a container from it, started at once. You can give it a name, published ports (`8080:80`), environment variables (`KEY=value`), volume bindings (`/host/path:/container/path`, `:ro` for read-only) and a command, and choose to delete it when it stops.
- **Pull**: the image again from its registry, for a newer one under the same tag.
- **Push…**: the image to a registry, under the name you give it (`ghcr.io/owner/app:1.0`). If the name differs, the image is tagged with it first. Log in to the registry first (see [Registries](#registries)).
- **Delete…** and **Copy Image ID**.

**Pull Image…** on the Images node pulls a new image by name (`nginx`, `postgres:17`, `ghcr.io/owner/name:tag`). The Images node's **Pull and Push** tab shows the output of pulls and pushes, and the status bar says when one is done.

## Cleaning up

Each group's right-click menu deletes what's unused, after asking:

- **Delete Stopped Containers…**
- **Delete Unused Images…**: the dangling ones, which have no tag and no container.
- **Delete Unused Networks…**
- **Delete Unused Volumes…**: the anonymous ones no container uses. Named volumes are kept.

## Networks and volumes

Select one for its **Labels** and its **Inspection**. Each has **Delete…**, which asks first, and a **Copy** item for its id or name. Docker's own networks (`bridge`, `host`, `none`) can't be deleted. Deleting an image that a container uses fails, and the status bar says why.

## Registries

The **Registries** node lists the registries you've added in Settings, plus those Docker has credentials for (from `docker login`). Each shows whether you're logged in. **Add Registry…** opens Docker's settings, where the list is.

Select a registry to list its repositories; select a repository to list its tags. For Docker Hub, these are your own repositories, so you need to be logged in. A registry that doesn't list its repositories says so. A tag offers **Pull** (or double-click it) and **Copy Reference**.

A registry offers:

- **Log In…**: your user name and a password or access token, given to `docker login`. Docker keeps the credentials in its own credential store, as it does when you log in from a terminal.
- **Log Out**.
- **Pull Image…**.

To list a registry's repositories and tags, OxIDE uses the credentials Docker keeps and asks the registry's API itself. A registry on this machine (`localhost:5000`) is reached over plain HTTP, as Docker allows; every other registry is reached over HTTPS.

## Run configurations

Docker adds three [run configuration](doc:run-configurations) types. Each runs in the Run window, and Stop stops it.

- **Docker Compose**: `docker compose up` for one or more Compose files, for all their services or the ones you name, optionally building images first. A Compose file (`compose.yaml`, `docker-compose.yml` and their `.override` variants) has a ▶ on its `services:` line, which runs all of them, and on each service.
- **Dockerfile**: builds an image from a Dockerfile, with a tag and a context folder, then (optionally) runs a container from it, with a name and extra `docker run` options (`-p 8080:80 -e KEY=value`). A Dockerfile has a ▶ on its first `FROM`, which builds it with the tag `<folder>:dev` and runs it.
- **Docker Image**: runs a container from an image, with a name, `docker run` options and a command. The container is deleted when it stops.

They use the `docker` program and context from Docker's settings.

## Settings

**Settings ▸ Build, Execution, Deployment ▸ Docker**:

- **Docker executable**: the `docker` program. Leave it empty to use the one on your `PATH`, or where Docker Desktop, OrbStack or Homebrew installs it.
- **Registries**: registries to show in the Services window (`ghcr.io`, `registry.gitlab.com`, `localhost:5000`, `docker.io` for Docker Hub).
- **Context**: the Docker context to connect to, as `docker context ls` lists them. This can be the local daemon, or another machine's over SSH or TCP. Leave it empty to use the current context.

Changing either reconnects at once.
