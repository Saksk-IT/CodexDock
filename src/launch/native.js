// Local renderer adapter. Manager lookup adapted from Cockpit Tools' session_rpc.js.
// Only serializable status fields cross the pipe. No DOM input, approval replies,
// global listeners, or fallback sends via another connection.
async request => {
  const expires = Date.now() + 9500
  if (location.origin !== 'app://-' && (location.protocol !== 'app:' || location.hostname !== '-')) return null
  if (location.pathname !== '/index.html') return null
  const scripts = [...document.scripts].map(s => s.src).filter(s => /^app:\/\/-\/assets\/\d+\.[a-f0-9]+\.js$/.test(s))
  const modules = await Promise.allSettled(scripts.map(s => import(s)))
  let pool, desktop
  for (const entry of modules) {
    const runtime = entry.value?.__webpack_require__
    if (!runtime?.c || !runtime.m) continue
    for (const id of Object.keys(runtime.c)) {
      const obj = runtime.c[id]?.exports
      if (obj && Object.hasOwn(obj, 'appServices') && Object.hasOwn(obj, 'setAppServices') &&
          typeof runtime.m[id] === 'function' && Function.prototype.toString.call(runtime.m[id]).includes('setAppServices')) {
        pool = obj.appServices?.appServerManagers
        desktop = obj.appServices?.desktopApplication
        if (pool) break
      }
    }
    if (pool) break
  }
  if (!pool || typeof desktop?.quit !== 'function') return null
  const connection = await pool.open('local')
  if (connection?.status !== 'ready') return null
  const manager = connection.manager
  try {
    const rpc = (method, params, timeoutMs=4000) => manager.sendRequest(method, params, {priority:'interactive', timeoutMs})
    const mac = request.platform === 'macos'
    let identity
    const account = async () => {
      const {account, userId} = await rpc('account/read', {refreshToken:false})
      if (mac) identity = {email:account?.email,plan:account?.planType,workspace:account?.workspaceName,userId}
      return account?.type === 'chatgpt' && typeof account.email === 'string' &&
        account.email.trim().toLowerCase() === request.email?.trim().toLowerCase() &&
        (!request.user || userId === request.user) &&
        (!mac || request.workspaceName == null || account.workspaceName === request.workspaceName) &&
        (!request.workspace || !account.accountId || account.accountId === request.workspace)
    }
    const last = async threadId => {
      const page = await rpc('thread/turns/list', {threadId,limit:1,sortDirection:'desc',itemsView:'notLoaded'})
      if (!Array.isArray(page?.data)) throw Error()
      return page.data[0]
    }
    const read = async threadId => {
      const {thread} = await rpc('thread/read', {threadId,includeTurns:false})
      if (thread?.id !== threadId || !['active','idle','notLoaded','systemError'].includes(thread.status?.type)) throw Error()
      return thread
    }
    const local = t => t.source === 'vscode' && t.originator === 'Codex Desktop' && !t.parentThreadId &&
      !t.attachedToThreadId && !t.ephemeral && !t.agentRole && !t.agentNickname &&
      (!t.threadSource || t.threadSource === 'user') && t.modelProvider === 'openai'
    const norm = p => mac ? p : String(p).replace(/^\\\\\?\\/,'').replaceAll('/','\\').toLowerCase()
    const same = (t, expected) => local(t) && (!mac || (t.path === expected.path && t.ephemeral === false)) &&
      norm(t.cwd) === norm(expected.cwd) &&
      (t.projectId ?? null) === expected.project && (!expected.model || !t.model || t.model === expected.model)
    // Cockpit Tools' stop-window check, repeated on the pinned manager at
    // the last read before sending. Only the helper supplies a recorded stop.
    const interruptedHere = (turn, stop) => Number.isSafeInteger(stop?.start) &&
      Number.isSafeInteger(stop.end) && stop.start > 0 && stop.end >= stop.start && stop.end - stop.start <= 30 &&
      turn.status === 'interrupted' && turn.error == null &&
      (turn.completedAt === null || (Number.isSafeInteger(turn.completedAt) &&
        turn.completedAt >= stop.start && turn.completedAt <= stop.end))
    const unchanged = async expected => {
      const t = await last(expected.id)
      return t?.id === expected.turn && t.status === expected.state &&
        (!mac || t.status !== 'interrupted' || interruptedHere(t,expected.stop)) &&
        (!mac || t.status !== 'inProgress' || (t.error == null && t.completedAt == null)) &&
        (t.status !== 'failed' || t.error?.codexErrorInfo === expected.error)
    }
    const quotaFailure = expected => expected?.state === 'failed' && expected.error === 'usageLimitExceeded' &&
      typeof expected.turn === 'string' && expected.turn.length > 0
    // A loaded thread can retain systemError after the turn has ended. Only
    // accept it with the pinned quota failure and a fresh unchanged() check.
    const ready = (status, expected) => {
      if (!mac) return status.type === 'idle'
      const flags = status.activeFlags
      if (flags != null && (!Array.isArray(flags) || flags.length)) return false
      return status.type === 'idle' || (status.type === 'systemError' && quotaFailure(expected))
    }
    const loaded = async () => {
      const ids = new Set(), cursors = new Set()
      let cursor = null
      do {
        if (cursors.has(cursor)) throw Error()
        cursors.add(cursor)
        const page = await rpc('thread/loaded/list', {cursor,limit:100})
        if (!Array.isArray(page?.data)) throw Error()
        for (const id of page.data) {
          if (typeof id !== 'string') throw Error()
          ids.add(id)
        }
        cursor = page.nextCursor
      } while (cursor)
      return ids
    }
    if (request.op === 'probe') return {connected:true, count:(await loaded()).size}
    if (request.op === 'quit') {
      if (request.email && !(await account())) return {mismatch:true}
      const ids = await loaded()
      const targets = new Map((mac ? request.targets ?? [] : []).map(t => [t.id,t]))
      const running = [...targets.values()].filter(t => t.state === 'inProgress')
      const canClose = async (thread, expected) => request.activeQuit === true &&
        expected?.state === 'inProgress' && thread.status.type === 'active' &&
        Array.isArray(thread.status.activeFlags) && !thread.status.activeFlags.length &&
        same(thread,expected) && await unchanged(expected)
      for (const id of ids) {
        const thread = await read(id)
        if (thread.status.type === 'active') {
          if (mac && await canClose(thread,targets.get(id))) continue
          const waiting = mac && (!Array.isArray(thread.status.activeFlags) || thread.status.activeFlags.length > 0)
          return {busy:true,reason:waiting ? 'waiting' : 'active'}
        }
        if (!mac) continue
        const expected = targets.get(id)
        if (!ready(thread.status,expected)) {
          if (thread.status.activeFlags?.length) return {busy:true,reason:'waiting'}
          if (!expected && thread.status.type === 'systemError') return {busy:true,reason:'otherError'}
          return {busy:true,reason:'unverified'}
        }
        if (expected && (!same(thread,expected) || !(await unchanged(expected)))) return {busy:true,reason:'changed'}
      }
      if (mac && running.length) {
        if (!(await account())) return {mismatch:true}
        // Another loaded but previously idle chat can start while the
        // selected turns are being read. Its ID would not be new.
        for (const id of ids) {
          const expected = targets.get(id)
          if (expected?.state === 'inProgress') continue
          const thread = await read(id)
          if (!ready(thread.status,expected) ||
              (expected && (!same(thread,expected) || !(await unchanged(expected))))) {
            return {busy:true,reason:'changed'}
          }
        }
        for (const expected of running) {
          if (!ids.has(expected.id) || !(await canClose(await read(expected.id),expected))) {
            return {busy:true,reason:'changed'}
          }
        }
      }
      // A new chat may have loaded while the other chats were checked.
      if (mac) {
        const current = await loaded()
        if ([...current].some(id => !ids.has(id)) || running.some(t => !current.has(t.id))) {
          return {busy:true,reason:'changed'}
        }
      }
      if (Date.now() >= expires) return {busy:true,reason:'timeout'}
      if (mac && running.length) {
        const stopStart = Math.floor(Date.now()/1000)
        desktop.quit({relaunch:false})
        return {quitting:true,stopStart}
      }
      desktop.quit({relaunch:false})
      return {quitting:true}
    }
    if (!(await account())) return {mismatch:true}
    if (mac && request.op === 'limits') {
      // Bound both reads within the outer 12 s request. No retry of a mutation.
      const budget = Math.min(8000, expires - Date.now())
      if (budget <= 0) return {dockFailure:'quota_read_timeout'}
      const began = Date.now()
      let limits
      try { limits = await rpc('account/rateLimits/read', null, budget) }
      catch (err) {
        const late = Date.now()-began >= budget-50 || err?.name === 'TimeoutError' || err?.code === 'ETIMEDOUT'
        return {dockFailure:late ? 'quota_read_timeout' : 'quota_unavailable'}
      }
      return {identity,rateLimits:limits.rateLimitsByLimitId?.codex ?? limits.rateLimits,
        rateLimitResetCredits:limits.rateLimitResetCredits,
        accountId:limits.accountId,ordinaryUsageAllowed:limits.ordinaryUsageAllowed}
    }
    if (request.op === 'open') {
      const t = await read(request.id)
      if (!local(t) || (mac && t.cwd !== request.cwd)) return {skip:true}
      await desktop.showMainWindow({path:'/local/'+t.id})
      return {opened:true}
    }
    if (request.op === 'scan') {
      const ids = mac && request.only ? new Set() : await loaded()
      const wanted = new Set(request.ids)
      for (const id of wanted) ids.add(id)
      const list = [...ids]
      const results = []
      for (let i=0; i<list.length; i+=8) {
        const block = await Promise.all(list.slice(i,i+8).map(async id => {
          const t = await read(id)
          const active = t.status.type === 'active'
          if (!active && !wanted.has(id)) return null
          const flags = t.status.activeFlags
          const latest = await last(id)
          const detail = mac ? {
            source:t.source,originator:t.originator,modelProvider:t.modelProvider,
            path:t.path,name:typeof t.name === 'string' ? t.name.slice(0,140) : null,
            updatedAt:t.updatedAt,status:t.status,ephemeral:t.ephemeral,hasError:latest?.error != null
          } : {}
          return {id,active,local:local(t),cwd:t.cwd,model:t.model,project:t.projectId,...detail,
            waiting:active && (!Array.isArray(flags) || flags.length > 0),
            turn:latest?.id,state:latest?.status,completed:latest?.completedAt,
            error:typeof latest?.error?.codexErrorInfo === 'string' ? latest.error.codexErrorInfo : null}
        }))
        results.push(...block.filter(Boolean))
      }
      return {rows:results}
    }
    const id=request.id
    let thread = await read(id)
    if (!same(thread,request) || !(await unchanged(request))) return {skip:true}
    if (request.op === 'stop') {
      if (mac || thread.status.type !== 'active' || request.state !== 'inProgress') return {skip:true}
      if (request.beforeClose && thread.status.activeFlags?.length !== 0) return {skip:true}
      if (Date.now() >= expires) return {skip:true}
      await rpc('turn/interrupt',{threadId:id,turnId:request.turn})
      return {stopping:true}
    }
    if (request.op !== 'start' || !request.prompt?.trim() || !['failed','interrupted'].includes(request.state)) return null
    if (mac && !quotaFailure(request) && !(request.state === 'interrupted' && request.stop)) return {skip:true}
    if (thread.status.type === 'notLoaded') {
      const restored = await rpc('thread/resume',{threadId:id,excludeTurns:true})
      thread = restored.thread
      const policy = x => String(x).replaceAll('-','').toLowerCase()
      const sandbox = policy(restored.sandbox?.type)
      if (thread?.id !== id || !same(thread,request) || norm(restored.cwd) !== norm(request.cwd) ||
          (request.model && restored.model !== request.model) ||
          policy(restored.approvalPolicy) !== policy(request.approval) ||
          !request.sandboxes.includes(sandbox)) return {policy:true}
    }
    if (!(await account()) || !(await unchanged(request))) return {skip:true}
    thread=await read(id)
    if (!same(thread,request) || !ready(thread.status,request) || Date.now() >= expires) return {skip:true}
    // The local user may have finished another turn during the idle read.
    if (mac && (!(await unchanged(request)) || Date.now() >= expires)) return {skip:true}
    const reply=await rpc('turn/start',{threadId:id,input:[{type:'text',text:request.prompt,text_elements:[]}]})
    // Showing a single restored chat must never delay or invalidate the
    // receipt. Multi-thread batches leave the foreground selection alone.
    if (mac && request.reveal && reply?.turn?.id && reply.turn.id !== request.turn) {
      Promise.resolve().then(() => desktop.showMainWindow({path:'/local/'+id})).catch(() => {})
    }
    return {started:reply?.turn?.id}
  } finally {
    manager?.[Symbol.dispose]?.()
  }
}
