---
id: profile-ci
title: GitHub Actions and GitLab CI/CD
group: Languages
order: 97
summary: Writing GitHub Actions workflows and GitLab CI/CD files: completion of jobs, steps, stages, contexts and action inputs; inspections; Go to Declaration; New ▸ GitHub Workflow; shell highlighting in run and script blocks.
---
OxIDE knows two kinds of CI file beyond plain YAML: GitHub Actions workflows (`.github/workflows/*.yml`) and GitLab CI/CD files (`.gitlab-ci.yml`). The YAML language server checks them against their published schemas (keys, values, their documentation). On top of that, OxIDE understands what the file itself defines: its jobs, steps and stages. That part turns on in projects that have a workflows folder or a `.gitlab-ci.yml`.

## GitHub Actions workflows

- **Completion** ({{action:editor.completeCode}}):
  - in `needs:`, the workflow's other jobs;
  - inside an expression (in double braces after `$`), the contexts (`github`, `env`, `vars`, `job`, `steps`, `runner`, `secrets`, `strategy`, `matrix`, `needs`, `inputs`) and functions (`contains`, `startsWith`, `hashFiles`, `success`…), then what each holds: `github.` and `runner.` their properties; `env.` the variables the workflow sets; `inputs.` its `workflow_dispatch` and `workflow_call` inputs; `matrix.` the job's matrix keys; `steps.` the job's step ids, then `outputs`, `outcome` and `conclusion`; `needs.` the jobs it needs, then `outputs` (and each job's outputs) and `result`;
  - under a step's `with:`, the inputs of the action it `uses`, with their descriptions and which are required. A local action (`uses: ./path`) is read from its `action.yml`; a public repository's (`owner/repo@ref`) is fetched from GitHub once and remembered.

![Completion in a GitHub Actions expression: after steps., the ids of the job's steps](screenshot:ci-expression-completion)

- **Inspections** (Settings ▸ Editor ▸ Inspections ▸ CI ▸ GitHub Actions):
  - a `needs:` naming a job that isn't in the workflow, or the job itself;
  - `steps.<id>` naming no step of the job, and `needs.<job>` naming a job it doesn't need;
  - inputs under `with:` the action doesn't have, and required inputs that are missing.
- **Go to Declaration** ({{action:editor.gotoDeclaration}}): from a `needs:` entry or `needs.<job>` to the job, from `steps.<id>` to the step, and from `uses: ./path` to the local action's `action.yml`.
- **New ▸ GitHub Workflow** in the Project view makes `.github/workflows/<name>.yml` from a starting workflow (in the folder itself when it's the workflows folder).

## GitLab CI/CD files

- **Completion:** job names in `needs:` (`- name` or `- job: name`) and `dependencies:`; jobs and hidden templates (`.base`) in `extends:`; stage names in `stage:` (the file's `stages:`, else GitLab's `build`, `test` and `deploy`, and always `.pre` and `.post`).
- **Inspections** (CI ▸ GitLab CI/CD): `needs`, `dependencies` and `extends` naming a job the file doesn't have (or the job itself), and a `stage` that isn't in `stages`.
- **Go to Declaration:** from those names to the job, or to the stage in `stages:`.

## Shell in CI files

The commands in a workflow's `run:` and a GitLab job's `script:`, `before_script:` and `after_script:` are highlighted as shell, as in a script file.

Jobs that come from other files (GitLab's `include:`) aren't known, so a `needs:` naming one is reported; turn the inspection off for such files if that's how your pipeline is built.
