---
id: mobile-devices
title: Mobile devices
group: Agents
order: 72
summary: Following and answering your coding agents' sessions from the OxIDE app on your phone or tablet: turning it on, pairing a phone, what a phone may do, revoking it, the audit log, and how it's kept safe.
---
The OxIDE app on your iPhone, iPad, or Android phone or tablet lists your coding agents' sessions in every recent project, open here or not, shows their transcripts as they work, and lets you answer their permission requests and questions, send prompts, stop them and start new ones. Your phone connects directly to your Mac, over your local network or your VPN: nothing goes through anyone else's server.

> **The app runs on** iPhone and iPad, and on phones and tablets with Android 12 or later. On Android it needs a screen lock and a fingerprint or face set up.

It's off until you turn it on, and only phones you pair here can connect. A tablet pairs and works as a phone does, and this page says "phone" for both.

## Turn it on

1. Open **Settings ▸ Tools ▸ Mobile Devices**.
2. Turn on **Allow paired phones to connect**.

OxIDE listens on your Mac's address on its local network. To reach it over a VPN (Tailscale, WireGuard), put the VPN's address of your Mac in **Listen on**; several addresses are separated by commas. **Port** is 47800 unless you change it.

**Turn off after** stops listening when no phone has connected for that long (24 hours unless you change it). Turn it on again on the same page.

## See whether a phone is connected

While **Allow paired phones to connect** is on, a phone button shows in the title bar, left of the run configurations. Its dot says how things stand:

- **filled green:** a phone is connected;
- **a ring:** OxIDE is listening, and no phone is connected;
- **amber, with the phone dimmed:** OxIDE isn't listening, because it turned itself off or couldn't start.

![The phone button in the title bar, left of the run configurations, with a green dot: a phone is connected](screenshot:phone-button)

Point at it to see which phone is connected, or why OxIDE isn't listening. Click it to [manage your devices](doc:mobile-devices#manage-devices).

## Pair a phone

1. In **Settings ▸ Tools ▸ Mobile Devices**, click **Pair a Device…** ({{action:ide.companionPair}}). If OxIDE isn't listening yet, click **Turn On and Pair**: it turns on **Allow paired phones to connect**, with the addresses and port shown on the page. A QR code shows, good for two minutes and one phone; the time left is under it, and **New Code** shows another once it expires.
2. Choose what the phone may do (below).
3. Open the app on your phone and point its camera at the code. The camera is the only way to pair: if the app says it's off, tap **Open Settings** there and allow it.
4. OxIDE asks whether to pair the phone and shows a six-digit code. **Check that your phone shows the same code.** If it doesn't, someone else scanned the code: click **Don't Pair**.
5. Click **Pair**. You can still change what the phone may do here first.

## What a phone may do

Each phone has its own permissions, which you choose when you pair it and change in **Manage Devices…**:

| Permission | Lets the phone | On at first |
|---|---|---|
| **Watch** | List the sessions of every recent project, show their transcripts, and show what the Preview window shows and the files agents open | Yes |
| **Answer** | Answer permission requests and questions, and allow or refuse what agents ask OxIDE to do (run, build, debug, push) | Yes |
| **Prompt** | Send prompts (with pictures and videos), change the queued ones, stop a session, choose its model, start a session in an open or recent project, change the preview | Yes |
| **Modes** | Switch a session's mode, and prompt or answer a session in a mode that asks less, such as Auto or Accept Edits | No |
| **Allow Always** | Answer a permission request with Allow Always | No |

Each agent names the modes that still ask before it runs tools, and those that ask less but don't skip permission requests altogether (such as Auto or Accept Edits). A phone may drive a session in one that asks less, or switch to one, only with the **Modes** permission; without it, it can watch and stop the session, and tells you where to allow it.

Whatever the permissions, a phone never switches a session to a mode that skips permission requests, and it can't prompt or answer a session that's already in one: it can only watch and stop it. An agent that names no modes can only be watched from a phone.

## Find a session

The app lists the sessions Agent Sessions lists here: those open in a tab and those closed, of the open project and your other recent ones, grouped by project with the last used first. It keeps the list, so the sessions are there as soon as you open the app, and brings it up to date when it has connected. While your Mac can't be reached, the list doesn't say what each session is doing.

On a tablet the list is on the left and the session you choose is on the right. Tap the sidebar button at the top to hide the list or show it again. In a narrow window, a session opens over the list, as on a phone.

To find one, type in the search field at the bottom of the list. It shows the sessions with every word you type in their title, project or agent, in any order. It searches the list, not what was said in the sessions, and works while your Mac can't be reached too. Tap × beside the field to see the whole list again.

To make a long list shorter, tap a project's heading: its sessions collapse into that line, which says how many there are and whether any needs your input, has failed or is working. Tap it again to show them. The app remembers what you collapsed, for each Mac. A search finds sessions in collapsed projects too.

The dot at the top of the list shows the connection to your Mac: filled when connected, a ring when not. Tap it to see why your Mac can't be reached, and tap **Try Again** to connect at once.

OxIDE and the app don't have to be the same age: most updates to one work with the other as it is. When they can't work together, the app says which is behind:

- **OxIDE on your Mac is too new for this version of the app:** update the app on your phone.
- **OxIDE on your Mac is too old for this version of the app:** update OxIDE, and restart it if it was open.

The phone stays paired.

Tap a session that's closed on your Mac and its agent loads it there, without adding a tab to your editor. That can take a few seconds; meanwhile the app shows its saved copy, if you've read the session on this phone before. A session whose project you haven't trusted on your Mac doesn't open from a phone. If no project is open on your Mac, open one first.

What you do in it from the phone doesn't add a tab either, even while its agent works. The Agent Sessions window shows what it's doing, and opening it there gives it a tab, with everything done from the phone in its transcript. A session you only read is closed again 10 minutes after you leave it.

To have these sessions open in a tab behind the one you're working in instead, turn off **Load sessions opened on a phone without a tab** in **Settings ▸ Tools ▸ Mobile Devices**. Sessions you [start from your phone](doc:mobile-devices#start-a-session-from-your-phone) always open in a tab.

A session that runs in its agent's own interface, in a Terminal tab, isn't listed.

## See what needs you

While the app is open, short messages slide in at the top, over whatever it shows:

- a session you aren't looking at is waiting for a response, has finished or has stopped with an error: tap **Open** to go to it;
- a prompt or an answer you sent has reached your Mac;
- an agent opened a file for you, or another app's MCP client asks for something while you're in a session: tap **Show**.

Several stack up, the newest in front. Tap the stack to open it out, and tap anywhere else to close it. Swipe a message up or to the side to send it away; otherwise it goes by itself after a few seconds. A message that a session is waiting goes as soon as it's answered, on your Mac or here. Nothing shows while the app is closed or in the background.

## Read a session

A session's transcript reads as it does here. Steps the agent takes one after another are folded into one line that says what they did, such as "Ran 3 commands · Read 2 files"; tap it to list them, and tap a step to see what it printed. While the agent works, the line names the step it's on. Changes to files always stay in sight. A table too wide for the phone scrolls sideways: it fades at the side with more columns. While the agent works, the last line says what it's doing, such as "Running a command…" or "Thinking…", or that it's waiting for your answer.

When an agent asks you to approve its plan, the whole plan shows above the buttons.

## Choose the model and mode

Above the app's message field, as beside the prompt here, are the session's model and its permission mode. Tap one to choose another. The model needs the **Prompt** permission, the mode **Modes**. Modes that skip permission requests aren't offered.

**Stop**, beside the field while the agent works or waits for your answer, ends its turn, as Stop does here. A question it was asking closes unanswered, and a prompt you sent meanwhile goes next.

## See and change queued messages

What you send while the agent works waits until it's done, whether you sent it from the phone or here. The waiting messages show above the app's message field, the next one first, with **+2** and the like for what's attached. Tap one to read all of it.

With the **Prompt** permission, tap **…** beside a message to:

- **Edit** it in the message field. It keeps its place in the queue and its attachments. Tap × to leave it as it was. If the agent gets to it before you send your change, your text stays in the field.
- **Send Now**: the agent stops what it's doing and gets this message next. It's offered while the agent works.
- **Remove** it, unsent.

A very long message shows only its start on the phone; edit it on your Mac. In a session whose mode a phone can't drive, you can still remove messages.

## Answer questions

With the **Answer** permission, an agent's questions show in the transcript as they do on your Mac: each with its choices, what each one means and which is recommended. Tap your answers, or **Other** to type one of your own where the question takes it, then **Submit**; it turns on once every question has an answer. Several questions come one at a time: **Next** and **Previous** go between them, as does tapping the bars at the top, which are colored for the questions you've answered. **Skip** declines the questions. Whichever of your Mac and your phone answers first counts.

## Allow what agents ask OxIDE to do

Agents can ask OxIDE to run a command or a run configuration, build, debug, push a branch or create a pull request, and OxIDE asks you first. With the **Answer** permission you can answer from your phone too: the card shows who asks and everything that would be done, with the same buttons as on your Mac. It's at the end of the agent's session, or at the top of the session list when another app's MCP client asked.

- Whichever of your Mac and your phone answers first counts.
- A request too long to show whole can be refused on the phone, but only allowed on your Mac.
- **Don't ask again** is only on your Mac.
- In a project in Safe Mode, the phone says that the agent is waiting. Trust the project on your Mac to let it go on.

## See a preview

While a project's [Preview window](doc:live-preview) has a preview, the app lists it under **Previews**, above the sessions, and a session in that project has a preview button at the top. It shows a picture of the preview, or what the build said if it failed. Pinch or double-tap to zoom.

With the **Prompt** permission you can pick another of the file's previews, the device, and **Light** or **Dark**, and refresh it. This changes the Preview window on your Mac too, and opens it if it's hidden. Which file it shows is up to you on your Mac, or to an agent.

- The picture is taken when the preview has been built or changed. It isn't live: animations don't play, and you can't tap in it.
- Nothing changes from the phone while the project is in Safe Mode.
- Pictures aren't kept on the phone.

## Read a file an agent opens

When an agent opens a file in the editor to show you, a message at the top of the session says so: tap **Show** to read it, at the line it was opened at. The files button at the top of the session lists the last ones. A file another app's MCP client opened is in the session list, under **Opened for you**.

You see the file as it was when the agent opened it, and can't change it. Of a long file, the part around that line is shown. Only files in the project are shown, and they aren't kept on the phone.

## Send pictures and videos

With the **Prompt** permission, tap the paperclip beside the app's message field to add pictures and videos from your library, or copy one in another app, touch and hold the field and choose **Paste**: up to 8 a message, each at most 100 MB. If what you copied has text too, Paste pastes the text. They show above the field; tap × on one to remove it. When you send, the phone uploads them to your Mac, and the message reaches the session with them attached, as if you'd attached them here. 

The app shows the pictures and videos in your messages above their text, whether you sent them from the phone or attached them here, and those the agent showed you (a screenshot of what it changed, say) on its side of the chat. Tap a picture to open it over the whole screen: swipe sideways for the session's other pictures and videos, pinch or double-tap to zoom, tap to hide the controls, and swipe down (or tap the close button) to put it back. Tap a video to play it there: it streams from your Mac as it plays, with play, pause and a scrubber, and it pauses when you swipe to another. The app keeps these pictures with its saved copy of the session, and erases them with it. If a file is no longer on your Mac, the app shows its name.

Your Mac keeps what you send in OxIDE's data folder, under `media`. Anything a message didn't end up sending is deleted when the phone disconnects.

## When you leave the app

The app stays connected for about 20 seconds after you switch to another app or lock your phone, so a quick look elsewhere doesn't interrupt it. After that it disconnects, and it connects again when you come back. Your sessions keep working on your Mac meanwhile.

## Start a session from your phone

With the **Prompt** permission, tap **+** in the app's session list (or **New Session** when there are none). Choose a project and an agent, and type what it should do if you like. The phone offers only the agents that are on and can start, and only those that ask before running tools (an agent a phone can only watch isn't offered).

The projects open on your Mac come first, then your other [recent projects](doc:getting-started#the-welcome-screen) that the Mac trusts. Starting a session in one that isn't open opens it in a new window on your Mac (your other windows stay as they are), and the session starts there. A project the Mac doesn't trust isn't offered: open it on the Mac and trust it first.

If the project is in a Git repository, choose where the session works under **Works in**: **Local**, the project's folder, or **New Worktree**, a [worktree](doc:coding-agents#sessions-in-a-worktree) of its own on a new branch, so the agent can't touch your working copy. The session's transcript names the branch. If the worktree can't be made, the app says why and the session doesn't start.

The session opens on your Mac in a tab behind the one you're working in, so nothing you're typing there is interrupted, and its transcript says it was started from your phone. On the phone it opens as soon as the agent has started it, and your prompt is sent to it then. If the agent can't start (it's off, needs you to sign in on the Mac, or takes more than two minutes), the app says why.

Everything the phone does shows in the session's transcript ("Answered “Allow” from My iPhone"), as if you'd done it here, and is written to the audit log. The app asks for your face or fingerprint when it opens, and that lasts until you quit it. On Android it asks again after 12 hours, or when you send something after unlocking the app with your PIN.

## Manage devices

**Manage Devices…** in **Settings ▸ Tools ▸ Mobile Devices** (or click the phone button in the title bar) lists the paired phones: whether each is connected, when it last was, and its permissions, which you can change there.

- **Revoke** stops a phone at once: its connections close and it can't connect again. The next time it tries, OxIDE tells it it was revoked, and the app erases what it keeps of your sessions and its keys. The list says whether that's **pending** (the phone hasn't connected since), **sent**, or **received** by the phone.
- **Forget** removes the phone from the list. Forget a revoked phone only once it has received the revocation: after that OxIDE can't tell it to erase anything, and only the app's own expiry (30 days without reaching your Mac) clears what it keeps.
- **Open Audit Log** opens the record of every pairing, connection and act. It names what was done and in which session, never what you typed in a prompt (only its length).

When a paired phone connects from an address it hasn't used before, a notification says so.

## How it's kept safe

- The connection is TLS 1.3, both ways, with keys pinned when you pair: your Mac and your phone only talk to each other. There are no passwords or tokens to steal.
- The phone's keys are in its secure hardware (the Secure Enclave on an iPhone or iPad, StrongBox or the trusted environment on Android); the Mac's is in the Keychain. Answers and prompts are signed by a key that needs your face or fingerprint: the check the app made when it opened. On Android, adding a fingerprint or face to the phone ends that key, and you pair again.
- The phone can only do what the table above says, each checked by OxIDE as well as the app. A phone can't start a command, read files or change settings itself: it can only allow what an agent has asked to run.
- OxIDE limits how often a phone may act, and stops answering an address that fails to connect too often.
- The list of paired phones is sealed: if someone edits it, OxIDE sets it aside and trusts no phone until you pair again.
