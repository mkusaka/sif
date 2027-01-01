# Interactive terminal

`Terminal` is a cloneable handle. `Shared` owns immutable configuration, the
coordinator and render event boxes, loop senders, worker cancellation and the
one-shot become slot. `State` owns the renderer's output half, its windows,
and all user-visible mutable terminal state. The input thread takes the input
half once, after terminal initialization. Other threads use its cancel handle.

## Locks and workers

- Acquire `ui` before `state` if both are needed. Coordinator updates and
  status snapshots take only `state`. Never wait on a channel while holding it.
- The render worker detaches a priority-ordered request batch from `req_box`
  before acquiring `ui` and `state`. It may render focus/resize notifications
  into the event-loop inbox. The queue itself is never held during rendering.
- The event loop normally holds only `state` while applying actions. Before a
  synchronous command, release `state`, acquire `ui`, and take `state` again to
  alter renderer modes or redraw. Release `state` during process I/O so status
  and coordinator updates remain live. Info commands called from rendering
  already own `ui`; they must not acquire it recursively.
- Each preview thread receives an `Arc<PaneShared>` and an immutable request
  snapshot. It uses the pane command lock to serialize startup and cancellation;
  it never takes `state`. The output reader sends bounded batches and wakes the
  pane worker on output or process exit; request cancellation wakes the same
  worker. A worker observes exit without reaping, then retires the process
  group under the command lock while reaping. This keeps cancellation from
  signaling a reused PID. Render requests carry a pane ID and generation so
  late output cannot repaint a discarded preview.
- Background command startup and cancellation share a registry lock. Workers
  own and reap their children; the registry holds cancellation handles and
  temporary paths, not borrowed children. No process lock may acquire `state`.
  `become` runs only after renderer shutdown and child reaping.

## Channels

- The coordinator `EventBox<Event<SearchRequest>>` coalesces reader, matcher,
  search and exit events. A replacement search request keeps a pending reload;
  a newer reload owns its files and the discarded reload is cleaned up.
- `EventBox<ReqEvent>` coalesces render events by request kind, including
  distinct display/delay kinds for each pane. It is not the action inbox.
- The main inbox distinguishes keys, internal events, timers, server actions
  and versioned callbacks. Drain internal events only with other internal
  events, and callbacks only with other callbacks, deferring unrelated messages.
  Timer and server messages acknowledge receipt to bound outstanding work.
  Input has a separate barrier: one read per permit, after start actions.
  `CancelHandle::cancel` interrupts the currently armed read; `stop` also prevents
  subsequent waits during shutdown. The input spinner sleeps on a condition
  variable when ingestion is idle.
- Each pane has a separate coalescing command inbox. Cancellation belongs to a
  specific request; quitting takes priority over a pending enqueue.
- The reader still coalesces input notifications on a short interval; finishing
  wakes the coalescer immediately. The HTTP accept loop blocks in a cancellable
  readiness wait. HTTP backpressure and status-lock retries are bounded, and the
  popup's input FIFO still retries opening for writing when the reader has not opened it yet.
  A `load` binding waits for the final match result: reaching EOF does not make an
  already queued partial result complete.

## Ownership and files

- `mod.rs`: shared and state groups, constructor, coordinator request types.
- `layout.rs`: size calculations, border/label data, window creation and layout.
- `render.rs`: prompt/info/header/footer/list drawing and text metrics. Drawing
  passes the renderer and the target window as disjoint mutable borrows.
- `list.rs`: displayed vs. latest list, match and selection state, focus/wait,
  cursor movement and line caches. Work with borrowed `ItemRef` in hot paths;
  use an owned chunk reference only when retaining an item beyond its merger.
- `preview.rs`: pane identity, thread, command scheduling, windows and drag.
  `preview_render.rs`: preview metrics, wrapping, graphics and drawing.
- `placeholder.rs`: command arguments, item-set snapshots and substitution.
  `exec.rs`: execution, environment, background jobs and temporary files.
  `status.rs`: bounded state locking and status JSON.
- `event_loop.rs`: startup, render worker, event batching and binding lifetime.
  `actions_*.rs`: action groups, including the loop closures local to them.
  An invocation carries its binding slot across `trigger`, `wait` and `rebind`
  so cycling arguments do not mutate unrelated copies of identical actions.
- `../coordinator.rs`: the interactive portion of the Go `Run`. Pass the
  pattern that produced each result to `Terminal::update_list` so drawing
  never consults a newer search's token cache. The reader accepts `OsStr`
  commands and `OsString` environment entries, including reload placeholders
  and child failure events. The tty and FIFO paths share select-based readiness.
- `sif-tui` and the core renderer share `sif_util::width` for byte graphemes and
  widths. Set the renderer's ambiguous-width policy before creating windows.
  `Window::link_begin` takes the original byte URI and parameters.
