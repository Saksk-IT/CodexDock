// Run the shared renderer adapter against an offline desktop service. Only
// module loading is replaced. No installed application or account is required.
const assert = require('node:assert/strict')
const { readFileSync } = require('node:fs')
const { join } = require('node:path')
const { runInNewContext } = require('node:vm')
const source = readFileSync(join(__dirname,'../../src/launch/native.js'),'utf8')
const original = {
  id:'thread-a', cwd:'/Project', path:'/home/sessions/rollout-thread-a.jsonl',
  projectId:'project-a', source:'vscode', originator:'Codex Desktop',
  ephemeral:false, modelProvider:'openai', model:'demo', status:{type:'notLoaded'}
}
const old = {id:'old',status:'failed',error:{codexErrorInfo:'usageLimitExceeded'}}
const target = {id:original.id,cwd:original.cwd,path:original.path,project:original.projectId,model:original.model,
  state:old.status,turn:old.id,error:old.error.codexErrorInfo}
const request = {
  op:'start',platform:'macos',email:'demo@example.invalid',user:'user',workspace:'workspace',
  ...target,approval:'on-request',sandboxes:['workspacewrite'],prompt:'continue'
}

async function scenario(change={}, opts={}) {
  let thread = {...original,...opts.thread}
  let latest = opts.turn || old
  let disposed = 0, started = 0, resumed = 0, stopped = 0, reads=0, quits=0, lists=0
  let otherReads=0
  const opened=[]
  const manager = {
    async sendRequest(method, params, options) {
      if (method === 'account/rateLimits/read') {
        assert.ok(options.timeoutMs > 4000 && options.timeoutMs <= 8000)
        if (opts.timeout) throw Object.assign(Error('private details'), {name:'TimeoutError'})
      }
      if (params?.threadId === 'other' && opts.other) {
        assert.equal(method,'thread/read')
        return {thread:{...original,id:'other',status: ++otherReads > 1 && opts.otherStarted
          ? {type:'active',activeFlags:[]} : opts.other}}
      }
      if (params?.threadId) assert.equal(params.threadId, original.id)
      switch(method) {
        case 'account/read': return {account:{type:'chatgpt',email:request.email,accountId:request.workspace},userId:request.user}
        case 'account/rateLimits/read':return {rateLimitsByLimitId:{codex:{available:true}},privateField:'unrelated'}
        case 'thread/loaded/list':
          return {data:(++lists > 1 && opts.newChat) || opts.other ? [original.id, 'other'] : [original.id]}
        case 'thread/read':
          if (++reads === 2 && opts.race) latest = {id:'manual',status:'completed'}
          if (reads === 2 && opts.waiting) thread = {...thread,status:{type:'active',activeFlags:['waitingOnApproval']}}
          return {thread}
        case 'thread/turns/list':return {data:[latest]}
        case 'thread/resume':
          assert.equal(params.excludeTurns,true)
          resumed++
          thread = {...thread,status:{type:'idle'}}
          return {thread,cwd:thread.cwd,model:original.model,sandbox:{type:'workspaceWrite'},approvalPolicy:'on-request'}
        case 'turn/interrupt':
          assert.equal(params.turnId,latest.id)
          stopped++
          return {}
        case 'turn/start':
          started++
          assert.equal(params.input[0].text,request.prompt)
          if (opts.lost) throw Error('response lost')
          return {turn:{id:'native-turn'}}
        default:throw Error('unexpected request '+method)
      }
    },
    [Symbol.dispose]() {disposed++}
  }
  const appServices={desktopApplication:{
    quit(opts){assert.equal(opts.relaunch,false);quits++},
    showMainWindow({path}){opened.push(path)}
  },
    appServerManagers:{async open(host){assert.equal(host,'local');return {status:'ready',manager}}}}
  const runtime={c:{1:{exports:{appServices,setAppServices(){}}}},m:{1:function setAppServices(){}}}
  const run=runInNewContext(source.replace('import(s)','fixture(s)'),{
    location:{origin:'app://-',pathname:'/index.html'},
    document:{scripts:[{src:'app://-/assets/10.abcdef.js'}]},Symbol,
    fixture:async()=>({__webpack_require__:runtime})
  })
  let reply
  try { reply=await run({...request,...change}) }
  catch(e){if(!opts.lost || e.message!=='response lost')throw e}
  assert.equal(disposed,1)
  return {reply,started,resumed,stopped,quits,opened}
}

async function test(){
  const fresh=await scenario({reveal:true})
  assert.equal(fresh.reply.started,'native-turn')
  assert.equal(fresh.started,1)
  assert.equal(fresh.resumed,1)
  assert.deepEqual(fresh.opened,['/local/thread-a'])
  const loaded=await scenario({},{thread:{status:{type:'idle'}}})
  assert.equal(loaded.started,1)
  assert.equal(loaded.resumed,0)
  assert.deepEqual(loaded.opened,[])
  assert.deepEqual((await scenario({op:'open'})).opened,['/local/thread-a'])
  assert.deepEqual((await scenario({op:'open',cwd:'/Elsewhere'})).opened,[])
  const idle={thread:{status:{type:'idle'}}}
  assert.equal((await scenario({op:'quit'},idle)).quits,1)
  assert.equal((await scenario({op:'quit'},{...idle,newChat:true})).quits,0)
  assert.equal((await scenario({op:'quit',user:'other'},idle)).quits,0)
  // A quota failure leaves the loaded desktop thread in systemError.
  // Only the exact failed turn rechecked for this switch may clear that guard.
  const quota = {thread:{status:{type:'systemError'}}}
  const quit = {op:'quit',targets:[target]}
  const observed = (await scenario({op:'scan',ids:[original.id]},quota)).reply.rows[0]
  assert.equal(observed.active,false)
  assert.equal(observed.status.type,'systemError')
  assert.equal(observed.error,'usageLimitExceeded')
  const switched = await scenario(quit,{...quota,other:{type:'idle'}})
  assert.equal(switched.quits,1)
  assert.equal(switched.stopped,0)
  assert.equal(switched.started,0)
  assert.equal((await scenario({},quota)).started,1)
  assert.equal((await scenario({op:'quit'},quota)).quits,0)
  assert.equal((await scenario({...quit,platform:undefined},quota)).quits,1)
  assert.equal((await scenario({platform:undefined},quota)).started,0)
  for(const opts of [
    {...quota,other:{type:'active',activeFlags:[]}},
    {...quota,other:{type:'systemError'}},
    {...quota,other:{type:'notLoaded'}},
    {...quota,newChat:true},
    {...quota,thread:{...quota.thread,source:'cli'}},
    {...quota,thread:{...quota.thread,projectId:'elsewhere'}},
    {...quota,turn:{...old,id:'another'}},
    {...quota,turn:{...old,status:'completed'}},
    {...quota,turn:{...old,error:{codexErrorInfo:'rateLimitExceeded'}}},
    {thread:{status:{type:'systemError',activeFlags:['waitingOnApproval']}}},
    {thread:{status:{type:'idle',activeFlags:['waitingOnUserInput']}}},
    {thread:{status:{type:'active',activeFlags:[]}}}
  ])assert.equal((await scenario(quit,opts)).quits,0)
  assert.equal((await scenario(quit)).quits,0)
  assert.equal((await scenario(quit,{...quota,other:{type:'systemError'}})).reply.reason,'otherError')
  assert.equal((await scenario(quit,{...quota,other:{type:'active',activeFlags:['approval']}})).reply.reason,'waiting')
  assert.equal((await scenario(quit,{...quota,other:{type:'active',activeFlags:[]}})).reply.reason,'active')
  const timed=await scenario({op:'limits'},{timeout:true})
  assert.equal(timed.reply.dockFailure,'quota_read_timeout')
  assert.equal(JSON.stringify(timed.reply).includes('private details'),false)
  assert.equal(timed.started+timed.quits,0)
  assert.equal((await scenario({},{...quota,race:true})).started,0)
  assert.equal((await scenario({},{thread:{status:{type:'systemError',activeFlags:['approval']}}})).started,0)
  for(const [change,opts] of [
    [{turn:'other'}],[{email:'other@example.invalid'}],[{workspace:'other'}],[{user:'other'}],
    [{cwd:'/project'}],[{path:'/other'}],[{project:'other'}],[{approval:'never'}],[{sandboxes:[]}],
    [{},{thread:{originator:'cli'}}],[{},{thread:{model:'other'}}],
    [{},{thread:{source:'cli'}}],[{},{thread:{status:{type:'active',activeFlags:['waitingOnUserInput']}}}],
    [{},{race:true}]
  ])assert.equal((await scenario(change,opts)).started,0)
  assert.equal((await scenario({},{lost:true})).started,1)
  const pause={op:'stop',state:'inProgress',beforeClose:true}
  const activeTurn={id:old.id,status:'inProgress',completedAt:null}
  const active={thread:{status:{type:'active',activeFlags:[]}},turn:activeTurn}
  const runningTarget={...target,state:'inProgress',error:null}
  const closeActive={op:'quit',activeQuit:true,targets:[runningTarget]}
  const closed=await scenario(closeActive,active)
  assert.equal(closed.quits,1)
  assert.equal(closed.stopped+closed.started,0)
  assert.ok(Number.isSafeInteger(closed.reply.stopStart) && closed.reply.stopStart>0)
  for(const options of [
    {...active,newChat:true},{...active,waiting:true},{...active,race:true},
    {...active,other:{type:'active',activeFlags:[]}},
    {...active,other:{type:'idle'},otherStarted:true},
    {...active,other:{type:'active',activeFlags:['waitingOnUserInput']}},
    {...active,turn:{...activeTurn,id:'other'}},
    {...active,turn:{...activeTurn,error:{message:'other'}}},
    {...active,thread:{status:{type:'active'}}},
    {...active,thread:{status:{type:'idle'}}},
    {...active,thread:{status:{type:'active',activeFlags:['waitingOnApproval']}}},
  ])assert.equal((await scenario(closeActive,options)).quits,0)
  for(const patch of [{activeQuit:false},{targets:[]},{targets:[target]},{user:'other'},{platform:undefined}])
    assert.equal((await scenario({...closeActive,...patch},active)).quits,0)
  const afterStop={state:'interrupted',error:null,stop:{start:10,end:13}}
  const interrupted={id:old.id,status:'interrupted',completedAt:12}
  for(const completedAt of [10,13,null]){
    const resumed=await scenario(afterStop,{turn:{...interrupted,completedAt}})
    assert.equal(resumed.started,1)
    assert.equal(resumed.resumed,1)
  }
  for(const patch of [{completedAt:9},{completedAt:14},{completedAt:undefined},{completedAt:'11'},
    {error:{message:'cancelled'}},{id:'new'},{status:'failed'},{status:'completed'},{status:'cancelled'}])
    assert.equal((await scenario(afterStop,{turn:{...interrupted,...patch}})).started,0)
  for(const patch of [{stop:null},{stop:{start:0,end:14}},{stop:{start:10,end:50}},{stop:{start:13,end:10}}])
    assert.equal((await scenario({...afterStop,...patch},{turn:interrupted})).started,0)
  for(const opts of [{race:true},{waiting:true},quota,active])
    assert.equal((await scenario(afterStop,{...opts,turn:interrupted})).started,0)
  assert.equal((await scenario(afterStop,{turn:interrupted,lost:true})).started,1)
  for(const flags of [[],['waitingOnApproval']]){
    const state={thread:{status:{type:'active',activeFlags:flags}},turn:{id:old.id,status:'inProgress'}}
    assert.equal((await scenario(pause,state)).stopped,0)
    assert.equal((await scenario({op:'quit'},state)).quits,0)
    assert.equal((await scenario({...pause,platform:undefined},state)).stopped,flags.length?0:1)
    const scan=await scenario({op:'scan',ids:[original.id]},state)
    assert.equal(scan.reply.rows[0].waiting,flags.length>0)
    assert.equal(scan.reply.rows[0].path,original.path)
  }
  const {reply}=await scenario({op:'limits'})
  assert.equal(reply.rateLimits.available,true)
  assert.equal(reply.identity.email,request.email)
  assert.equal(reply.privateField,undefined)
  const windows=await scenario({platform:undefined,cwd:'/project',path:undefined})
  assert.equal(windows.started,1)
  console.log('PASS desktop RPC, original thread, active guards, approval, lost receipt and platform paths')
}
test().catch(e=>{console.error(e);process.exitCode=1})
