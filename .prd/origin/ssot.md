# origin — fixed target (sopen back to the machine the owner came from, with no ssh that way)

Status: done (2026-12-03; opened 2026-11-24) — scope item 6's `sopen B` shipped, `../16-sopen-ssh.md`.

This file fixes the target of the origin workstream, which covers owner message 24. It is not
reinterpreted during the loop; a change of scope comes only from a new owner message, quoted here
verbatim.

## Owner message (verbatim)

Message 24 (2026-11-24; the owner sent it twice, the first copy cut off mid-sentence; this is the
whole second copy):

> 그리고 별도로 이거 연구해줘 지금은 서로 연결되고 ssh로 접속할수 있어야 모든 기능을 쓸수 있는데
>
> A(터미널) -> B(작업머신) 일경우 ssh B로 해서 B에서 sopen --target A 명령 하면 B에서 "ssh A"가 되야 작동하는데 이걸 좀 생각해봐
>
> A에서 B로 ssh만 될경우에도 B 쉘에서 sopen --target origin origin:~/A.mp3
>
> 이게 되려면 어떻게 해야할까? ssh를 포함한 extended-ssh를 구현해서 ssh 대신 써야할까?
>
> 이거는 별도로 리서치해줘
>
> 의도: A에서 B로만 접속이 가능할경우. B애세 sopen 타겟을 어떻게 A로 할수 있을지. 보안 문제로 B에서는 A로 접속을 못하는 상태로 하고 싶음.
> 일종의 A에서 B로 뭔가 포트를 열어두고 작업을 해야하지 하는 방법 ㅁ라고 가장 엘레강스한 방법이 뭐가 있을까 그냥
>
> A에서 ssh B해서 B에서 자연스럽게 작업하고 싶음
> 아니면 A에서 sopen allow B  같은 명령을 미리 실행하고 ssh B로 가서 할수 있든가(이러면 spen allow B명령이 B로 ssh 타고 들어가서 거시서 뭔가 설정을 미리 해두는 거지 포트 열고 포트 접속할수 있게 키 발급하고 A에서 오픈한 포트를 B ip에서만 접속할수 있게 열고  등등의 철저한 보안처리)

Message 32 (2026-12-01), verbatim — it chooses the route:

> 아 그리고 릴리즈 한다음에 이거 리뷰하고 진행상황 확인해주고 작업
>
> 아 그전에 이걸 내가 지시했는데 그러니까 일방적으로 a -> b로만 ssh 할수 있을경우 b에서 a는 호스트 이름도 모르고 ssh 도 못할경우에도 b로 들어가서 b에서 sopen target을 a로 할수 있도록 요구 했었는데 이거 이렇게 구현해줘
>
> "ssh b"대신에 "sopen b" 하면 b에 ssh 된거랑 똑같은데 단시 b안에서의 sopen이 강제로 --target에 a로 하게 해줘. 이렇게 구현하는게 가장 심플하고 확실한 것 같음. 이렇게 해서 아예 b에서 sopen을 설치 하지 않아도 자동으로 ssh 하고 나서 필요한 것을 b에 설치 처리도 해주고 이거 리서치해서 이렇게 진행해줘

## Fixed scope

1. **The situation.** The owner sits at A (a terminal) and can ssh from A to B (a work machine).
   B must not be able to connect to A: no ssh from B to A, by the owner's security choice.
2. **The goal.** From B's shell, sopen still reaches A as its target: `sopen --target origin …`
   opens on A's screen (A's sopen, A's display) and `origin:~/A.mp3` names a file on A, which B's
   sopen can use. "origin" is the machine the owner's ssh session came from.
3. **Natural use.** The owner types `ssh B` on A and works on B as usual. A one-time setup command
   run on A beforehand (the owner's example: `sopen allow B`, which may go into B over ssh to
   prepare things) is acceptable; so is sopen's own ssh in place of ssh if it is clearly the most
   elegant way. Research decides among these.
4. **Thorough security.** What B can do through the setup is limited to sopen's requests to A,
   nothing more: no shell on A, no ssh to A, nothing reachable on A's network, a key or token per
   allowed machine, and access only from B (the owner's example: "a port A opened that only B's
   address can reach"). The research states the threat model and what a compromised B could still
   do.
5. **This is research first** (OR-R in `loop.md`). No code before the research and a spec.
6. **The route (message 32).** `sopen B` in place of `ssh B`: the same login, but inside it B's
   sopen opens on A, as `--target A` would, though B neither knows A's name nor can reach it; what B
   needs is installed by sopen itself, with nothing installed on B by hand. This replaces 11's
   `ForwardAgent` agent (route a2, planned, nothing built). Contract:
   [`../16-sopen-ssh.md`](../16-sopen-ssh.md); research
   [`../research/sopen-ssh.md`](../research/sopen-ssh.md) and
   [`../research/origin-wrapper-spike.md`](../research/origin-wrapper-spike.md).

Readings the workstream made on 2026-11-24 (reversible; the owner may change them):
- Message 23 (xtools runs as a TUI in the terminal by default, `../xtools/ssot.md`) makes the
  owner's terminal on A the natural place for xtools started on B; how A's terminal, A's GUI and
  A's files are reached from B is one design question.

Readings of message 32 made on 2026-12-01 (reversible; the owner may change them):
- "sopen b": the login when `b` is a literal `Host` in `~/.ssh/config`, the only argument, with no `:`
  or `/` and nothing at `./b`; otherwise `sopen b` keeps its meaning (a path, or a new text file), and
  `sopen ssh b` is the login whatever `b` is (16 §2).
- "강제로 --target에 a로": inside the session every plain open goes to A, over B's own `SOPEN_TARGET`
  and config `target`; an explicit `--here` or `--target` typed there still wins (16 §4).
- "필요한 것을 b에 설치": a small static client sopen carries for B's system and arch, put under B's
  `~/.local/share/sopen/remote/` and checked by its hash — not the 93 MB app, which needs a desktop's
  libraries (16 §5).
- Message 24's `origin:~/A.mp3` (B naming A's files) is not in this route: it would let B choose A's
  paths. Deferred, not dropped (16 §7).
