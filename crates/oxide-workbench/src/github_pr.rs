//! A pull request's page, as GitHub shows it (D-1148): its header, its
//! conversation (comments, reviews and their threads, commits pushed and
//! what happened to it), its status checks, reviewers, assignees, labels
//! and whether it can be merged. Read in one GraphQL query (more pages of
//! the timeline in more), typed here so the page draws cards from it.

use serde_json::Value;

use crate::github::{Pr, Repo, call, graphql};

/// Someone: their login and their picture's address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub login: String,
    pub avatar: String,
}

/// A reaction under a comment: GraphQL's `content` (`THUMBS_UP`…), how
/// many, and whether you're one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub content: String,
    pub count: u64,
    pub mine: bool,
}

impl Reaction {
    /// Its emoji.
    pub fn emoji(&self) -> &'static str {
        emoji(&self.content)
    }
}

/// The reactions GitHub offers, in its order, with their emoji.
pub const REACTIONS: [(&str, &str); 8] = [
    ("THUMBS_UP", "\u{1f44d}"),
    ("THUMBS_DOWN", "\u{1f44e}"),
    ("LAUGH", "\u{1f604}"),
    ("HOORAY", "\u{1f389}"),
    ("CONFUSED", "\u{1f615}"),
    ("HEART", "\u{2764}\u{fe0f}"),
    ("ROCKET", "\u{1f680}"),
    ("EYES", "\u{1f440}"),
];

pub fn emoji(content: &str) -> &'static str {
    REACTIONS
        .iter()
        .find(|(c, _)| *c == content)
        .map(|(_, e)| *e)
        .unwrap_or("")
}

/// A comment: the description, a comment on the conversation, a review's
/// text or a comment in a thread. `id` is GraphQL's (reactions).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: Person,
    /// `OWNER`, `MEMBER`, `COLLABORATOR`, `CONTRIBUTOR`, `NONE`…
    pub association: String,
    pub body: String,
    pub created: String,
    pub edited: bool,
    pub reactions: Vec<Reaction>,
    /// What GitHub calls it: `PullRequest` (the description),
    /// `IssueComment`, `PullRequestReview` or `PullRequestReviewComment`;
    /// which mutation edits it.
    pub kind: String,
    /// Its own page (Copy Link).
    pub url: String,
    /// You may edit it, or delete it.
    pub can_edit: bool,
    pub can_delete: bool,
}

/// A label: its name and colour (`rrggbb`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub color: String,
}

/// A commit in the pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub oid: String,
    pub headline: String,
    /// Its author: a GitHub user, or the name Git has.
    pub author: Person,
    pub date: String,
    pub url: String,
    /// Its checks' sum, if it has any.
    pub checks: Option<CheckState>,
}

/// A check's (or checks') state, as GitHub sums them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Success,
    Failure,
    Pending,
    Cancelled,
    Skipped,
    Neutral,
}

impl CheckState {
    /// A rollup's or a status's state (`SUCCESS`, `FAILURE`, `ERROR`,
    /// `PENDING`, `EXPECTED`).
    fn of_state(s: &str) -> Option<Self> {
        Some(match s {
            "SUCCESS" => Self::Success,
            "FAILURE" | "ERROR" => Self::Failure,
            "PENDING" | "EXPECTED" => Self::Pending,
            _ => return None,
        })
    }

    /// A check run's: still running, or how it ended.
    fn of_run(status: &str, conclusion: &str) -> Self {
        if status != "COMPLETED" {
            return Self::Pending;
        }
        match conclusion {
            "SUCCESS" => Self::Success,
            "CANCELLED" => Self::Cancelled,
            "SKIPPED" => Self::Skipped,
            "NEUTRAL" | "STALE" => Self::Neutral,
            _ => Self::Failure,
        }
    }

    /// It counts against merging (GitHub's "failing").
    pub fn failing(self) -> bool {
        matches!(self, Self::Failure | Self::Cancelled)
    }
}

/// A status check on the last commit: a check run (a workflow's job, an
/// app's check) or a commit status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    /// Its workflow's or app's name (empty for a commit status).
    pub group: String,
    pub state: CheckState,
    /// Queued, how long it took, or a status's description.
    pub summary: String,
    pub url: String,
}

/// A review thread on a line: its comments, oldest first, and the review
/// it started in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageThread {
    pub id: String,
    pub resolved: bool,
    pub outdated: bool,
    pub path: String,
    pub line: Option<u64>,
    /// `RIGHT`: the line is the new version's; `LEFT`: the old's.
    pub side: String,
    /// The diff around the line, as GitHub shows above the thread.
    pub hunk: String,
    /// The review its first comment belongs to (GraphQL id).
    pub review: String,
    pub comments: Vec<Comment>,
    /// You may resolve it, unresolve it, or reply in it.
    pub can_resolve: bool,
    pub can_unresolve: bool,
    pub can_reply: bool,
}

/// What happened to the pull request, besides comments and reviews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Labeled(Tag),
    Unlabeled(Tag),
    Assigned(String),
    Unassigned(String),
    ReviewRequested(String),
    ForcePushed {
        before: String,
        after: String,
    },
    Merged {
        commit: String,
        into: String,
    },
    Closed,
    Reopened,
    ReadyForReview,
    ConvertedToDraft,
    BranchDeleted(String),
    Renamed {
        from: String,
        to: String,
    },
    /// Mentioned from another issue or pull request.
    Referenced {
        title: String,
        number: u64,
        url: String,
    },
}

/// One entry of the conversation, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Comment(Comment),
    /// A review: its text, `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or
    /// `DISMISSED`; its threads are the page's whose `review` is its id.
    Review(Comment, String),
    Commit(Commit),
    Event {
        actor: Person,
        at: String,
        what: Event,
    },
}

/// A reviewer and what they said last: `APPROVED`, `CHANGES_REQUESTED`,
/// `COMMENTED`, or `None` while they're asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub person: Person,
    pub state: Option<String>,
}

/// What GitHub allows here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergeMethods {
    pub merge: bool,
    pub squash: bool,
    pub rebase: bool,
}

impl Default for MergeMethods {
    fn default() -> Self {
        Self {
            merge: true,
            squash: true,
            rebase: true,
        }
    }
}

/// A pull request's page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrPage {
    pub pr: Pr,
    pub viewer: Person,
    /// Its description, as a comment (its author, reactions).
    pub description: Comment,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub commit_count: u64,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` (still being worked out).
    pub mergeable: String,
    /// `CLEAN`, `DIRTY`, `BLOCKED`, `BEHIND`, `UNSTABLE`, `HAS_HOOKS`,
    /// `DRAFT` or `UNKNOWN`.
    pub merge_state: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`, or none needed.
    pub review_decision: Option<String>,
    pub can_update: bool,
    pub methods: MergeMethods,
    pub labels: Vec<Tag>,
    pub assignees: Vec<Person>,
    pub milestone: Option<String>,
    /// The milestone's number, which setting it takes.
    pub milestone_number: Option<u64>,
    pub reviewers: Vec<Reviewer>,
    pub participants: Vec<Person>,
    pub items: Vec<Item>,
    pub threads: Vec<PageThread>,
    /// The last commit's checks, and their sum.
    pub checks: Vec<Check>,
    pub rollup: Option<CheckState>,
    pub commits: Vec<Commit>,
}

impl PrPage {
    /// Checks still running.
    pub fn pending(&self) -> bool {
        self.checks.iter().any(|c| c.state == CheckState::Pending)
    }

    /// The threads a review started.
    pub fn threads_of<'a>(&'a self, review: &'a str) -> impl Iterator<Item = &'a PageThread> {
        self.threads.iter().filter(move |t| t.review == review)
    }

    /// How many comments the conversation has (comments, reviews with text
    /// and comments in threads; not the description), as GitHub's tab
    /// counts.
    pub fn conversation_count(&self) -> usize {
        let items = self
            .items
            .iter()
            .filter(|i| match i {
                Item::Comment(_) => true,
                Item::Review(c, _) => !c.body.trim().is_empty(),
                _ => false,
            })
            .count();
        items + self.threads.iter().map(|t| t.comments.len()).sum::<usize>()
    }
}

const COMMENT: &str = "__typename id url viewerCanUpdate author{login avatarUrl} authorAssociation body createdAt lastEditedAt \
reactionGroups{content viewerHasReacted reactors{totalCount}}";

const ACTOR: &str = "actor{login avatarUrl} createdAt";

fn timeline_nodes(teams: bool) -> String {
    let team = team(teams);
    format!(
        "pageInfo{{hasNextPage endCursor}} nodes{{__typename \
... on IssueComment{{{COMMENT} viewerCanDelete}} \
... on PullRequestReview{{{COMMENT} state submittedAt}} \
... on PullRequestCommit{{commit{{oid messageHeadline committedDate url author{{name user{{login avatarUrl}}}} statusCheckRollup{{state}}}}}} \
... on HeadRefForcePushedEvent{{{ACTOR} beforeCommit{{abbreviatedOid}} afterCommit{{abbreviatedOid}}}} \
... on LabeledEvent{{{ACTOR} label{{name color}}}} \
... on UnlabeledEvent{{{ACTOR} label{{name color}}}} \
... on AssignedEvent{{{ACTOR} assignee{{... on User{{login}}}}}} \
... on UnassignedEvent{{{ACTOR} assignee{{... on User{{login}}}}}} \
... on ReviewRequestedEvent{{{ACTOR} requestedReviewer{{__typename ... on User{{login}} {team}}}}} \
... on MergedEvent{{{ACTOR} commit{{abbreviatedOid}} mergeRefName}} \
... on ClosedEvent{{{ACTOR}}} \
... on ReopenedEvent{{{ACTOR}}} \
... on ReadyForReviewEvent{{{ACTOR}}} \
... on ConvertToDraftEvent{{{ACTOR}}} \
... on HeadRefDeletedEvent{{{ACTOR} headRefName}} \
... on RenamedTitleEvent{{{ACTOR} previousTitle currentTitle}} \
... on CrossReferencedEvent{{{ACTOR} source{{... on Issue{{number title url}} ... on PullRequest{{number title url}}}}}}}}"
    )
}

fn page_query(teams: bool) -> String {
    let team = team(teams);
    format!(
        "query($o:String!,$r:String!,$n:Int!){{viewer{{login avatarUrl}} \
repository(owner:$o,name:$r){{mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed \
pullRequest(number:$n){{{COMMENT} number title state isDraft merged url updatedAt \
headRefName headRefOid headRepository{{nameWithOwner}} baseRefName baseRefOid \
additions deletions changedFiles mergeable mergeStateStatus reviewDecision viewerCanUpdate \
labels(first:50){{nodes{{name color}}}} assignees(first:20){{nodes{{login avatarUrl}}}} milestone{{title number}} \
reviewRequests(first:20){{nodes{{requestedReviewer{{__typename ... on User{{login avatarUrl}} {team}}}}}}} \
latestOpinionatedReviews(first:20){{nodes{{state author{{login avatarUrl}}}}}} \
participants(first:30){{nodes{{login avatarUrl}}}} \
commits(last:1){{totalCount nodes{{commit{{statusCheckRollup{{state contexts(first:100){{nodes{{__typename \
... on CheckRun{{name status conclusion detailsUrl startedAt completedAt checkSuite{{app{{name}} workflowRun{{workflow{{name}}}}}}}} \
... on StatusContext{{context state description targetUrl}}}}}}}}}}}}}} \
reviewThreads(first:100){{nodes{{id isResolved isOutdated path line originalLine diffSide \
viewerCanResolve viewerCanUnresolve viewerCanReply \
comments(first:50){{nodes{{{COMMENT} viewerCanDelete diffHunk pullRequestReview{{id}}}}}}}}}} \
timelineItems(first:100){{{}}}}}}}}}",
        timeline_nodes(teams)
    )
}

fn more_query(teams: bool) -> String {
    format!(
        "query($o:String!,$r:String!,$n:Int!,$after:String){{repository(owner:$o,name:$r){{\
pullRequest(number:$n){{timelineItems(first:100,after:$after){{{}}}}}}}}}",
        timeline_nodes(teams)
    )
}

/// A team's name in a query, when the token may read it: GitHub gives
/// teams only to tokens with `read:org`, and fails the whole query
/// without it (`gh`'s token often lacks it). Without, a team shows as
/// "a team".
fn team(teams: bool) -> &'static str {
    if teams { "... on Team{name}" } else { "" }
}

/// Whether this run's token was refused teams' names: asked once, then
/// not again (until [`allow_teams`], after the token gains `read:org`).
static NO_TEAMS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the token was refused teams' names (they show as "a team").
pub fn teams_refused() -> bool {
    NO_TEAMS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Ask for teams' names again: the token may read them now.
pub fn allow_teams() {
    NO_TEAMS.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// Whether GitHub refused a query for a scope the token lacks.
pub fn scope_error(e: &str) -> bool {
    e.contains("required scopes") || e.contains("INSUFFICIENT_SCOPES")
}

/// The most pages of the timeline read (100 entries each).
const MAX_PAGES: usize = 20;

/// Pull request `n`'s page.
pub fn pr_page(api: &str, token: &str, repo: &Repo, n: u64) -> Result<PrPage, String> {
    let vars = serde_json::json!({ "o": repo.owner, "r": repo.name, "n": n });
    use std::sync::atomic::Ordering::Relaxed;
    let mut teams = !NO_TEAMS.load(Relaxed);
    let mut d = match graphql(api, token, &page_query(teams), vars.clone()) {
        Err(e) if teams && scope_error(&e) => {
            NO_TEAMS.store(true, Relaxed);
            teams = false;
            graphql(api, token, &page_query(false), vars)?
        }
        r => r?,
    };
    let mut pages = 1;
    loop {
        let info = d["repository"]["pullRequest"]["timelineItems"]["pageInfo"].clone();
        if !info["hasNextPage"].as_bool().unwrap_or(false) || pages >= MAX_PAGES {
            break;
        }
        let more = graphql(
            api,
            token,
            &more_query(teams),
            serde_json::json!({ "o": repo.owner, "r": repo.name, "n": n, "after": info["endCursor"] }),
        )?;
        let items = &more["repository"]["pullRequest"]["timelineItems"];
        let tl = &mut d["repository"]["pullRequest"]["timelineItems"];
        if let (Some(all), Some(new)) = (tl["nodes"].as_array_mut(), items["nodes"].as_array()) {
            all.extend(new.iter().cloned());
        }
        tl["pageInfo"] = items["pageInfo"].clone();
        pages += 1;
    }
    parse_page(&d, repo).ok_or_else(|| format!("No pull request #{n}"))
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

fn person(v: &Value) -> Person {
    Person {
        login: s(&v["login"]),
        avatar: s(&v["avatarUrl"]),
    }
}

fn comment(v: &Value) -> Comment {
    Comment {
        id: s(&v["id"]),
        author: if v["author"].is_null() {
            ghost()
        } else {
            person(&v["author"])
        },
        association: s(&v["authorAssociation"]),
        body: s(&v["body"]),
        created: v["submittedAt"]
            .as_str()
            .or(v["createdAt"].as_str())
            .unwrap_or("")
            .to_string(),
        edited: !v["lastEditedAt"].is_null(),
        reactions: v["reactionGroups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| {
                let count = g["reactors"]["totalCount"].as_u64().unwrap_or(0);
                (count > 0).then(|| Reaction {
                    content: s(&g["content"]),
                    count,
                    mine: g["viewerHasReacted"].as_bool().unwrap_or(false),
                })
            })
            .collect(),
        kind: s(&v["__typename"]),
        url: s(&v["url"]),
        can_edit: v["viewerCanUpdate"].as_bool().unwrap_or(false),
        can_delete: v["viewerCanDelete"].as_bool().unwrap_or(false),
    }
}

/// A deleted account, as GitHub calls it.
fn ghost() -> Person {
    Person {
        login: "ghost".into(),
        avatar: String::new(),
    }
}

fn tag(v: &Value) -> Tag {
    Tag {
        name: s(&v["name"]),
        color: s(&v["color"]),
    }
}

fn commit(c: &Value) -> Commit {
    let a = &c["author"];
    Commit {
        oid: s(&c["oid"]),
        headline: s(&c["messageHeadline"]),
        author: if a["user"].is_null() {
            Person {
                login: s(&a["name"]),
                avatar: String::new(),
            }
        } else {
            person(&a["user"])
        },
        date: s(&c["committedDate"]),
        url: s(&c["url"]),
        checks: c["statusCheckRollup"]["state"]
            .as_str()
            .and_then(CheckState::of_state),
    }
}

/// Seconds between two ISO 8601 times, if both are.
fn seconds(from: &str, to: &str) -> Option<i64> {
    Some(unix(to)? - unix(from)?)
}

/// "3m 20s", "45s": how long something took.
fn took(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, secs % 3600 / 60)
    }
}

fn check(v: &Value) -> Option<Check> {
    match v["__typename"].as_str()? {
        "CheckRun" => {
            let state = CheckState::of_run(
                v["status"].as_str().unwrap_or(""),
                v["conclusion"].as_str().unwrap_or(""),
            );
            let time = seconds(
                v["startedAt"].as_str().unwrap_or(""),
                v["completedAt"].as_str().unwrap_or(""),
            );
            let summary = match (state, time) {
                (CheckState::Pending, _) => match v["status"].as_str() {
                    Some("QUEUED") | Some("WAITING") | Some("PENDING") | Some("REQUESTED") => {
                        "Queued".to_string()
                    }
                    _ => "In progress".to_string(),
                },
                (CheckState::Success, Some(t)) => format!("Successful in {}", took(t)),
                (CheckState::Failure, Some(t)) => format!("Failing after {}", took(t)),
                (CheckState::Cancelled, Some(t)) => format!("Canceled after {}", took(t)),
                (CheckState::Skipped, _) => "Skipped".to_string(),
                (CheckState::Neutral, _) => "Neutral".to_string(),
                (CheckState::Success, None) => "Successful".to_string(),
                (CheckState::Failure, None) => "Failing".to_string(),
                (CheckState::Cancelled, None) => "Canceled".to_string(),
            };
            let suite = &v["checkSuite"];
            let group = suite["workflowRun"]["workflow"]["name"]
                .as_str()
                .or(suite["app"]["name"].as_str())
                .unwrap_or("")
                .to_string();
            Some(Check {
                name: s(&v["name"]),
                group,
                state,
                summary,
                url: s(&v["detailsUrl"]),
            })
        }
        "StatusContext" => Some(Check {
            name: s(&v["context"]),
            group: String::new(),
            state: CheckState::of_state(v["state"].as_str().unwrap_or(""))
                .unwrap_or(CheckState::Neutral),
            summary: s(&v["description"]),
            url: s(&v["targetUrl"]),
        }),
        _ => None,
    }
}

fn event(v: &Value) -> Option<Event> {
    let login = |x: &Value| {
        x["login"]
            .as_str()
            .or(x["name"].as_str())
            .unwrap_or(if x["__typename"] == "Team" {
                "a team"
            } else {
                "someone"
            })
            .to_string()
    };
    Some(match v["__typename"].as_str()? {
        "LabeledEvent" => Event::Labeled(tag(&v["label"])),
        "UnlabeledEvent" => Event::Unlabeled(tag(&v["label"])),
        "AssignedEvent" => Event::Assigned(login(&v["assignee"])),
        "UnassignedEvent" => Event::Unassigned(login(&v["assignee"])),
        "ReviewRequestedEvent" => Event::ReviewRequested(login(&v["requestedReviewer"])),
        "HeadRefForcePushedEvent" => Event::ForcePushed {
            before: s(&v["beforeCommit"]["abbreviatedOid"]),
            after: s(&v["afterCommit"]["abbreviatedOid"]),
        },
        "MergedEvent" => Event::Merged {
            commit: s(&v["commit"]["abbreviatedOid"]),
            into: s(&v["mergeRefName"]),
        },
        "ClosedEvent" => Event::Closed,
        "ReopenedEvent" => Event::Reopened,
        "ReadyForReviewEvent" => Event::ReadyForReview,
        "ConvertToDraftEvent" => Event::ConvertedToDraft,
        "HeadRefDeletedEvent" => Event::BranchDeleted(s(&v["headRefName"])),
        "RenamedTitleEvent" => Event::Renamed {
            from: s(&v["previousTitle"]),
            to: s(&v["currentTitle"]),
        },
        "CrossReferencedEvent" => {
            let src = &v["source"];
            Event::Referenced {
                title: s(&src["title"]),
                number: src["number"].as_u64()?,
                url: s(&src["url"]),
            }
        }
        _ => return None,
    })
}

fn item(v: &Value) -> Option<Item> {
    Some(match v["__typename"].as_str()? {
        "IssueComment" => Item::Comment(comment(v)),
        "PullRequestReview" => Item::Review(comment(v), s(&v["state"])),
        "PullRequestCommit" => Item::Commit(commit(&v["commit"])),
        _ => Item::Event {
            actor: if v["actor"].is_null() {
                ghost()
            } else {
                person(&v["actor"])
            },
            at: s(&v["createdAt"]),
            what: event(v)?,
        },
    })
}

/// The page from the query's `data` (`repo`: the repository asked about,
/// for a fork's head).
pub fn parse_page(d: &Value, repo: &Repo) -> Option<PrPage> {
    let r = &d["repository"];
    let p = &r["pullRequest"];
    let number = p["number"].as_u64()?;
    let description = comment(p);
    let labels: Vec<Tag> = nodes(&p["labels"]).map(tag).collect();
    let mut reviewers: Vec<Reviewer> = nodes(&p["latestOpinionatedReviews"])
        .map(|n| Reviewer {
            person: person(&n["author"]),
            state: Some(s(&n["state"])),
        })
        .collect();
    let requested: Vec<Person> = nodes(&p["reviewRequests"])
        .map(|n| {
            let r = &n["requestedReviewer"];
            Person {
                login: r["login"]
                    .as_str()
                    .or(r["name"].as_str())
                    .unwrap_or(if r["__typename"] == "Team" {
                        "a team"
                    } else {
                        ""
                    })
                    .to_string(),
                avatar: s(&r["avatarUrl"]),
            }
        })
        .filter(|p| !p.login.is_empty())
        .collect();
    // Asked again after reviewing: asked, not what they said before.
    reviewers.retain(|r| !requested.iter().any(|q| q.login == r.person.login));
    reviewers.extend(requested.iter().cloned().map(|person| Reviewer {
        person,
        state: None,
    }));
    let state = s(&p["state"]);
    let merged = p["merged"].as_bool().unwrap_or(false);
    let pr = Pr {
        number,
        title: s(&p["title"]),
        state: if state == "OPEN" { "open" } else { "closed" }.into(),
        draft: p["isDraft"].as_bool().unwrap_or(false),
        merged,
        author: description.author.login.clone(),
        head_ref: s(&p["headRefName"]),
        head_repo: p["headRepository"]["nameWithOwner"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| repo.full()),
        head_sha: s(&p["headRefOid"]),
        base_ref: s(&p["baseRefName"]),
        body: description.body.clone(),
        updated: s(&p["updatedAt"]),
        url: s(&p["url"]),
        labels: labels.iter().map(|l| l.name.clone()).collect(),
        reviewers: requested.iter().map(|p| p.login.clone()).collect(),
        node_id: s(&p["id"]),
        base_sha: s(&p["baseRefOid"]),
        lines: p["additions"].as_u64().zip(p["deletions"].as_u64()),
    };
    let last = p["commits"]["nodes"]
        .as_array()
        .and_then(|a| a.last())
        .map(|n| &n["commit"]["statusCheckRollup"]);
    let checks = last
        .map(|r| nodes(&r["contexts"]).filter_map(check).collect())
        .unwrap_or_default();
    let rollup = last
        .and_then(|r| r["state"].as_str())
        .and_then(CheckState::of_state);
    let threads = nodes(&p["reviewThreads"])
        .map(|t| {
            let comments: Vec<&Value> = nodes(&t["comments"]).collect();
            let first = comments.first();
            PageThread {
                id: s(&t["id"]),
                resolved: t["isResolved"].as_bool().unwrap_or(false),
                outdated: t["isOutdated"].as_bool().unwrap_or(false),
                path: s(&t["path"]),
                line: t["line"].as_u64().or(t["originalLine"].as_u64()),
                side: s(&t["diffSide"]),
                hunk: first.map(|c| s(&c["diffHunk"])).unwrap_or_default(),
                review: first
                    .map(|c| s(&c["pullRequestReview"]["id"]))
                    .unwrap_or_default(),
                comments: comments.into_iter().map(comment).collect(),
                can_resolve: t["viewerCanResolve"].as_bool().unwrap_or(false),
                can_unresolve: t["viewerCanUnresolve"].as_bool().unwrap_or(false),
                can_reply: t["viewerCanReply"].as_bool().unwrap_or(false),
            }
        })
        .collect();
    let items: Vec<Item> = nodes(&p["timelineItems"]).filter_map(item).collect();
    let commits = items
        .iter()
        .filter_map(|i| match i {
            Item::Commit(c) => Some(c.clone()),
            _ => None,
        })
        .collect();
    Some(PrPage {
        pr,
        viewer: person(&d["viewer"]),
        description,
        additions: p["additions"].as_u64().unwrap_or(0),
        deletions: p["deletions"].as_u64().unwrap_or(0),
        changed_files: p["changedFiles"].as_u64().unwrap_or(0),
        commit_count: p["commits"]["totalCount"].as_u64().unwrap_or(0),
        mergeable: s(&p["mergeable"]),
        merge_state: s(&p["mergeStateStatus"]),
        review_decision: p["reviewDecision"].as_str().map(str::to_string),
        can_update: p["viewerCanUpdate"].as_bool().unwrap_or(false),
        methods: MergeMethods {
            merge: r["mergeCommitAllowed"].as_bool().unwrap_or(true),
            squash: r["squashMergeAllowed"].as_bool().unwrap_or(true),
            rebase: r["rebaseMergeAllowed"].as_bool().unwrap_or(true),
        },
        labels,
        assignees: nodes(&p["assignees"]).map(person).collect(),
        milestone: p["milestone"]["title"].as_str().map(str::to_string),
        milestone_number: p["milestone"]["number"].as_u64(),
        reviewers,
        participants: nodes(&p["participants"]).map(person).collect(),
        items,
        threads,
        checks,
        rollup,
        commits,
    })
}

/// Update Branch: the base merged into the pull request's branch.
pub fn update_branch(api: &str, token: &str, repo: &Repo, pr: &Pr) -> Result<String, String> {
    call(
        api,
        token,
        "PUT",
        &format!("repos/{}/pulls/{}/update-branch", repo.full(), pr.number),
        Some(&serde_json::json!({ "expected_head_sha": pr.head_sha })),
    )
    .map(|_| format!("Updating #{}'s branch with {}", pr.number, pr.base_ref))
}

/// Ready for Review: a draft no longer.
pub fn mark_ready(api: &str, token: &str, pr: &Pr) -> Result<String, String> {
    graphql(
        api,
        token,
        "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){clientMutationId}}",
        serde_json::json!({ "id": pr.node_id }),
    )
    .map(|_| format!("#{} is ready for review", pr.number))
}

/// Back to a draft (GitHub's Convert to draft).
pub fn convert_to_draft(api: &str, token: &str, pr: &Pr) -> Result<String, String> {
    graphql(
        api,
        token,
        "mutation($id:ID!){convertPullRequestToDraft(input:{pullRequestId:$id}){clientMutationId}}",
        serde_json::json!({ "id": pr.node_id }),
    )
    .map(|_| format!("#{} is a draft again", pr.number))
}

/// Add your reaction to a comment (the description, a comment, a review),
/// or take it back.
pub fn toggle_reaction(
    api: &str,
    token: &str,
    subject: &str,
    content: &str,
    add: bool,
) -> Result<String, String> {
    let m = if add {
        "mutation($id:ID!,$c:ReactionContent!){addReaction(input:{subjectId:$id,content:$c}){clientMutationId}}"
    } else {
        "mutation($id:ID!,$c:ReactionContent!){removeReaction(input:{subjectId:$id,content:$c}){clientMutationId}}"
    };
    graphql(
        api,
        token,
        m,
        serde_json::json!({ "id": subject, "c": content }),
    )
    .map(|_| String::new())
}

/// The repository's labels: names and colours.
pub fn repo_labels(api: &str, token: &str, repo: &Repo) -> Result<Vec<Tag>, String> {
    let v = crate::github::get(
        api,
        token,
        &format!("repos/{}/labels?per_page=100", repo.full()),
    )?;
    Ok(v.as_array()
        .map(|a| a.iter().map(tag).collect())
        .unwrap_or_default())
}

/// Set the pull request's labels (`labels`) or assignees (`assignees`)
/// to exactly `names`.
pub fn set_issue_list(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    field: &str,
    names: &[String],
) -> Result<String, String> {
    call(
        api,
        token,
        "PATCH",
        &format!("repos/{}/issues/{n}", repo.full()),
        Some(&serde_json::json!({ field: names })),
    )
    .map(|_| String::new())
}

/// A comment's text changed: the description, a comment, a review's
/// summary or a comment in a thread (its `kind`, GraphQL's type name).
pub fn edit_comment(
    api: &str,
    token: &str,
    kind: &str,
    id: &str,
    body: &str,
) -> Result<String, String> {
    let m = match kind {
        "PullRequest" => {
            "mutation($id:ID!,$b:String!){updatePullRequest(input:{pullRequestId:$id,body:$b}){clientMutationId}}"
        }
        "IssueComment" => {
            "mutation($id:ID!,$b:String!){updateIssueComment(input:{id:$id,body:$b}){clientMutationId}}"
        }
        "PullRequestReview" => {
            "mutation($id:ID!,$b:String!){updatePullRequestReview(input:{pullRequestReviewId:$id,body:$b}){clientMutationId}}"
        }
        "PullRequestReviewComment" => {
            "mutation($id:ID!,$b:String!){updatePullRequestReviewComment(input:{pullRequestReviewCommentId:$id,body:$b}){clientMutationId}}"
        }
        other => return Err(format!("Can't edit a {other}")),
    };
    graphql(api, token, m, serde_json::json!({ "id": id, "b": body })).map(|_| String::new())
}

/// A comment deleted: one on the conversation, or one in a thread.
pub fn delete_comment(api: &str, token: &str, kind: &str, id: &str) -> Result<String, String> {
    let m = match kind {
        "IssueComment" => "mutation($id:ID!){deleteIssueComment(input:{id:$id}){clientMutationId}}",
        "PullRequestReviewComment" => {
            "mutation($id:ID!){deletePullRequestReviewComment(input:{id:$id}){clientMutationId}}"
        }
        other => return Err(format!("Can't delete a {other}")),
    };
    graphql(api, token, m, serde_json::json!({ "id": id })).map(|_| "Comment deleted".into())
}

/// A reply in a review thread (GraphQL's thread id).
pub fn reply_in_thread(api: &str, token: &str, thread: &str, body: &str) -> Result<String, String> {
    graphql(
        api,
        token,
        "mutation($id:ID!,$b:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$id,body:$b}){clientMutationId}}",
        serde_json::json!({ "id": thread, "b": body }),
    )
    .map(|_| String::new())
}

/// A milestone: its number and title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestone {
    pub number: u64,
    pub title: String,
    /// When it's due (`2026-12-31T08:00:00Z`), if it is.
    pub due: Option<String>,
}

/// The repository's open milestones, soonest due first (as GitHub lists
/// them).
pub fn milestones(api: &str, token: &str, repo: &Repo) -> Result<Vec<Milestone>, String> {
    let v = crate::github::get(
        api,
        token,
        &format!(
            "repos/{}/milestones?state=open&sort=due_on&direction=asc&per_page=100",
            repo.full()
        ),
    )?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(Milestone {
                number: m["number"].as_u64()?,
                title: s(&m["title"]),
                due: m["due_on"].as_str().map(str::to_string),
            })
        })
        .collect())
}

/// Set the pull request's milestone (its number), or clear it.
pub fn set_milestone(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    milestone: Option<u64>,
) -> Result<String, String> {
    call(
        api,
        token,
        "PATCH",
        &format!("repos/{}/issues/{n}", repo.full()),
        Some(&serde_json::json!({ "milestone": milestone })),
    )
    .map(|_| String::new())
}

/// Seconds since 1970 of an ISO 8601 time (`2026-12-03T10:20:30Z`, an
/// offset or fractions allowed).
pub fn unix(iso: &str) -> Option<i64> {
    let b = iso.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| iso.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut t = days * 86_400 + h * 3600 + mi * 60 + se;
    let rest = &iso[19..];
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let oh = rest.get(1..3)?.parse::<i64>().ok()?;
        let om = rest
            .get(4..6)
            .and_then(|m| m.parse::<i64>().ok())
            .unwrap_or(0);
        let off = oh * 3600 + om * 60;
        t -= if sign == '+' { off } else { -off };
    }
    Some(t)
}

/// Now, in seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// How long ago `iso` was, as GitHub says it: "just now", "5 minutes
/// ago", "yesterday", "3 days ago", then the date ("on Nov 3", with the
/// year when it isn't this one's).
pub fn ago(iso: &str, now: i64) -> String {
    let Some(t) = unix(iso) else {
        return String::new();
    };
    let d = (now - t).max(0);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    match d {
        0..60 => "just now".into(),
        60..3600 => plural(d / 60, "minute"),
        3600..86_400 => plural(d / 3600, "hour"),
        86_400..172_800 => "yesterday".into(),
        172_800..2_592_000 => plural(d / 86_400, "day"),
        _ => format!("on {}", short_date(iso, now)),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "Nov 3", or "Nov 3, 2025" in another year than `now`'s.
pub fn short_date(iso: &str, now: i64) -> String {
    let (Some(y), Some(m), Some(d)) = (
        iso.get(0..4).and_then(|x| x.parse::<i64>().ok()),
        iso.get(5..7).and_then(|x| x.parse::<usize>().ok()),
        iso.get(8..10).and_then(|x| x.parse::<u32>().ok()),
    ) else {
        return iso.to_string();
    };
    let month = MONTHS.get(m.wrapping_sub(1)).copied().unwrap_or("");
    let this_year = 1970 + now.div_euclid(31_556_952);
    if y == this_year {
        format!("{month} {d}")
    } else {
        format!("{month} {d}, {y}")
    }
}

/// "Dec 3, 2026": a day's heading on the Commits page.
pub fn long_date(iso: &str) -> String {
    let (Some(y), Some(m), Some(d)) = (
        iso.get(0..4),
        iso.get(5..7).and_then(|x| x.parse::<usize>().ok()),
        iso.get(8..10).and_then(|x| x.parse::<u32>().ok()),
    ) else {
        return iso.to_string();
    };
    let month = MONTHS.get(m.wrapping_sub(1)).copied().unwrap_or("");
    format!("{month} {d}, {y}")
}

/// "Owner", "Member", "Collaborator", "Contributor": the badge beside a
/// comment's author, as GitHub's; none for anyone else.
pub fn association(a: &str) -> Option<&'static str> {
    Some(match a {
        "OWNER" => "Owner",
        "MEMBER" => "Member",
        "COLLABORATOR" => "Collaborator",
        "CONTRIBUTOR" => "Contributor",
        "FIRST_TIME_CONTRIBUTOR" | "FIRST_TIMER" => "First-time contributor",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A page's `data` as GitHub answers it: one of every kind of entry.
    pub(crate) fn fixture() -> Value {
        serde_json::from_str(include_str!("github_pr_fixture.json")).unwrap()
    }

    fn repo() -> Repo {
        Repo {
            server: "https://github.com".into(),
            owner: "octo".into(),
            name: "hello".into(),
            remote: "origin".into(),
        }
    }

    #[test]
    fn a_token_without_read_org_still_gets_the_page() {
        // GitHub fails the whole query over a team's name without
        // `read:org`; the page asks again without teams.
        let refused = r#"{"data":null,"errors":[{"type":"INSUFFICIENT_SCOPES","message":"Your token has not been granted the required scopes to execute this query."}]}"#;
        let (api, log) = crate::github::tests::mock(vec![
            ("POST", "/graphql#Team{name}", 200, refused.to_string()),
            ("POST", "/graphql", 200, fixture().to_string()),
        ]);
        allow_teams();
        let p = pr_page(&api, "t", &repo(), 7).unwrap();
        assert_eq!(p.pr.number, 7);
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 2, "{log:?}");
        assert!(log[0].contains("Team{name}") && !log[1].contains("Team"));
        assert!(scope_error(
            "Your token has not been granted the required scopes"
        ));
    }

    #[test]
    fn a_page_reads_every_kind_of_entry() {
        let p = parse_page(&fixture()["data"], &repo()).unwrap();
        assert_eq!(p.pr.number, 7);
        assert_eq!(p.pr.state, "open");
        assert_eq!(p.pr.head_repo, "octo/hello");
        assert_eq!(p.viewer.login, "me");
        assert_eq!(p.description.author.login, "ann");
        assert_eq!(p.description.reactions.len(), 1);
        assert_eq!(p.description.reactions[0].emoji(), "\u{1f44d}");
        assert!(p.description.reactions[0].mine);
        assert_eq!((p.additions, p.deletions, p.changed_files), (120, 8, 4));
        assert_eq!(p.commit_count, 2);
        assert_eq!(p.merge_state, "BLOCKED");
        assert_eq!(p.review_decision.as_deref(), Some("CHANGES_REQUESTED"));
        assert!(!p.methods.rebase && p.methods.squash);
        assert_eq!(p.labels[0].color, "d73a4a");
        assert_eq!(p.milestone.as_deref(), Some("1.0"));
        assert_eq!(p.milestone_number, Some(1));
        // What you may do with each comment, and what edits it.
        assert_eq!(p.description.kind, "PullRequest");
        assert!(p.description.can_edit && !p.description.can_delete);
        // bob asked for changes; carol is asked.
        let rv: Vec<_> = p
            .reviewers
            .iter()
            .map(|r| (r.person.login.as_str(), r.state.as_deref()))
            .collect();
        assert_eq!(rv, [("bob", Some("CHANGES_REQUESTED")), ("carol", None)]);
        let kinds: Vec<&str> = p
            .items
            .iter()
            .map(|i| match i {
                Item::Comment(_) => "comment",
                Item::Review(..) => "review",
                Item::Commit(_) => "commit",
                Item::Event { what, .. } => match what {
                    Event::Labeled(_) => "labeled",
                    Event::ReviewRequested(_) => "requested",
                    Event::ForcePushed { .. } => "force",
                    Event::Referenced { .. } => "referenced",
                    _ => "event",
                },
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "commit",
                "labeled",
                "requested",
                "comment",
                "review",
                "force",
                "commit",
                "referenced"
            ]
        );
        assert_eq!(p.commits.len(), 2);
        assert_eq!(p.commits[1].checks, Some(CheckState::Failure));
        assert_eq!(p.commits[0].author.login, "Ann Smith", "no GitHub user");
        // The review's thread, with its reply.
        let Item::Review(review, state) = &p.items[4] else {
            panic!()
        };
        assert_eq!(state, "CHANGES_REQUESTED");
        let threads: Vec<_> = p.threads_of(&review.id).collect();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].comments.len(), 2);
        assert!(threads[0].can_resolve && threads[0].can_reply && !threads[0].can_unresolve);
        let rc = &threads[0].comments[0];
        assert_eq!(rc.kind, "PullRequestReviewComment");
        assert!(rc.url.ends_with("#discussion_r1"));
        assert!(!rc.can_edit && !rc.can_delete);
        let ic = p
            .items
            .iter()
            .find_map(|i| match i {
                Item::Comment(c) => Some(c),
                _ => None,
            })
            .unwrap();
        assert_eq!(ic.kind, "IssueComment");
        assert!(ic.can_edit && ic.can_delete);
        assert_eq!(threads[0].line, Some(12));
        assert!(threads[0].hunk.starts_with("@@"));
        assert_eq!(
            p.conversation_count(),
            4,
            "a comment, a review, 2 in its thread"
        );
        // Checks: passed, failed, running, a status.
        let checks: Vec<_> = p
            .checks
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.group.as_str(),
                    c.state,
                    c.summary.as_str(),
                )
            })
            .collect();
        assert_eq!(
            checks,
            [
                ("build", "CI", CheckState::Success, "Successful in 2m 5s"),
                ("test", "CI", CheckState::Failure, "Failing after 45s"),
                ("lint", "CI", CheckState::Pending, "In progress"),
                ("deploy/preview", "", CheckState::Success, "Deployed"),
            ]
        );
        assert!(p.pending());
        assert_eq!(p.rollup, Some(CheckState::Pending));
    }

    #[test]
    fn times_read_as_github_says_them() {
        let t = unix("2026-12-03T10:00:00Z").unwrap();
        assert_eq!(unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix("2026-12-03T12:00:00+02:00"), Some(t));
        assert_eq!(unix("2026-12-03T10:00:00.123Z"), Some(t));
        assert_eq!(ago("2026-12-03T10:00:00Z", t + 20), "just now");
        assert_eq!(ago("2026-12-03T10:00:00Z", t + 60), "1 minute ago");
        assert_eq!(ago("2026-12-03T10:00:00Z", t + 7200), "2 hours ago");
        assert_eq!(ago("2026-12-03T10:00:00Z", t + 90_000), "yesterday");
        assert_eq!(ago("2026-12-03T10:00:00Z", t + 3 * 86_400), "3 days ago");
        assert_eq!(
            ago("2026-12-03T10:00:00Z", t + 40 * 86_400),
            "on Dec 3, 2026"
        );
        assert_eq!(ago("2026-11-03T10:00:00Z", t), "on Nov 3");
        assert_eq!(long_date("2026-12-03T10:00:00Z"), "Dec 3, 2026");
        assert_eq!(took(125), "2m 5s");
    }
}
