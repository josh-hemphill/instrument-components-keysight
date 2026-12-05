using System.Diagnostics;
using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class ProcedureDmmProof {
 static readonly TimeSpan Bound=TimeSpan.FromSeconds(6);
 static void Require(bool ok,string message){if(!ok)throw new InvalidOperationException(message);}
 // This fake complete-query provider owns its access until Release, including
 // asynchronous cancellation cleanup. Its deadline is a transport deadline.
 sealed class Host(Script primary,Script sibling,bool deadline):IScpiConnector,IAsyncScpiConnector,IMessageIo,IAsyncMessageIo {
  IMessageIo? sync;IAsyncMessageIo? native;
  internal readonly TaskCompletionSource Entered=new(TaskCreationOptions.RunContinuationsAsynchronously),Release=new(TaskCreationOptions.RunContinuationsAsynchronously);
  internal int Reads,Clears,Active,Ended;
  public MessageCapabilities Capabilities=>sync?.Capabilities??native!.Capabilities;
  public IMessageIo Open(DriverOpenContext c){if(c.Candidate.Endpoint.Address=="sibling")return sibling.Open(c);sync=primary.Open(c);return this;}
  public async ValueTask<IAsyncMessageIo> OpenAsync(DriverOpenContext c,CancellationToken ct=default){if(c.Candidate.Endpoint.Address=="sibling")return await sibling.OpenAsync(c,ct);native=await primary.OpenAsync(c,ct);return this;}
  public void Write(string m)=>sync!.Write(m);
  public string Query(string m)=>QueryBounded(m,256);
  public string QueryBounded(string m,int n){
   if(m!=":READ?"||Interlocked.Increment(ref Reads)!=1)return sync!.QueryBounded(m,n);
   var start=Stopwatch.GetTimestamp();string? body=null;Exception? failure=null;Interlocked.Exchange(ref Active,1);
   try{try{body=sync!.QueryBounded(m,n);}catch(Exception e){failure=e;}Entered.TrySetResult();Release.Task.WaitAsync(Bound).GetAwaiter().GetResult();}
   finally{Interlocked.Exchange(ref Active,0);Interlocked.Increment(ref Ended);}
   if(deadline&&Stopwatch.GetElapsedTime(start)>=TimeSpan.FromMilliseconds(10))throw new DriverException(DriverErrorKind.Timeout,"Late complete READ query drained");
   if(failure is not null)System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(failure).Throw();return body!;
  }
  public ValueTask WriteAsync(string m,CancellationToken ct=default)=>native!.WriteAsync(m,ct);
  public ValueTask<string> QueryAsync(string m,CancellationToken ct=default)=>QueryBoundedAsync(m,256,ct);
  public async ValueTask<string> QueryBoundedAsync(string m,int n,CancellationToken ct=default){
   if(m!=":READ?"||Interlocked.Increment(ref Reads)!=1)return await native!.QueryBoundedAsync(m,n,ct);
   var start=Stopwatch.GetTimestamp();string? body=null;Exception? failure=null;Interlocked.Exchange(ref Active,1);
   try{try{body=await native!.QueryBoundedAsync(m,n,ct);}catch(Exception e){failure=e;}Entered.TrySetResult();await Release.Task.WaitAsync(Bound);}
   finally{Interlocked.Exchange(ref Active,0);Interlocked.Increment(ref Ended);}
   ct.ThrowIfCancellationRequested();
   if(deadline&&Stopwatch.GetElapsedTime(start)>=TimeSpan.FromMilliseconds(10))throw new DriverException(DriverErrorKind.Timeout,"Late complete READ query drained");
   if(failure is not null)System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(failure).Throw();return body!;
  }
  public void DeviceClear(){Clears++;sync!.DeviceClear();}
  public ValueTask DeviceClearAsync(CancellationToken ct=default){Clears++;return native!.DeviceClearAsync(ct);}
  public void Dispose(){sync?.Dispose();native?.Dispose();}
 }
 internal static async Task RunAsync(){
  var fixture=ProcedureDrivers.GeneratedCases.Create().Single(c=>c.Id.EndsWith("|fixed-dc-failure-clear-requalify",StringComparison.Ordinal));
  var count=0;
  foreach(var mode in Enumerable.Range(0,4))foreach(var stimulus in new[]{"caller","board","timeout","transport","late"}){
   var tape=fixture.Script.ToArray();Require(tape[27].Message==":READ?","Independent held READ index");
   tape[27]=tape[27] with{Response="+1.23456789E-02",Failure=stimulus=="timeout"?DriverErrorKind.Timeout:stimulus=="transport"?DriverErrorKind.Transport:null};
   var caps=new MessageCapabilities(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true);
   var script=new Script(tape,caps);var siblingScript=new Script([ScriptStep.Query(":ZERO:AUTO?","0"),ScriptStep.Close()],caps);var host=new Host(script,siblingScript,stimulus=="late");
   var board=new BusCoordinator();var key=new BusKey("held-dmm",0);board.RegisterBus(key);var endpoint=new Endpoint("scpi","primary");var other=new Endpoint("scpi","sibling");
   BusBinding[] routes=[new(endpoint,key,new(1)),new(other,key,new(2))];
   var bindings=new[]{endpoint,other}.Select(e=>new QualifiedScpiBinding(e,QualifiedScpiCommissioning.GpibScpiRevision2Confirmed)).ToArray();
   var factory=new QualifiedScpiFactory(QualifiedScpiModel.Agilent34401A,bindings,new CoordinatedConnector(host,board,routes),new CoordinatedAsyncConnector(host,board,routes));var registry=new DriverRegistry([factory]);var selection=new DriverSelection(DriverId:"keysight.34401a");var candidate=new DeviceCandidate(endpoint,new());
   var sync=mode==0?registry.Open(candidate,selection):null;var native=mode==1?await registry.OpenNativeAsync(candidate,selection):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,selection):null;var sibling=registry.Open(new(other,new()),selection);
   Task<CatalogReply> Invoke(CatalogRequest r,CancellationToken ct=default)=>mode==0?Task.FromResult(sync!.Invoke(r,ct)):mode==1?native!.InvokeAsync(r,ct):mode==2?worker!.InvokeAsync(r,ct):Task.FromResult(worker!.Invoke(r));
   using var caller=new CancellationTokenSource();Task<CatalogReply>? pending=null;Task<CatalogReply>? queued=null;var busCancel=stimulus=="board"||stimulus=="caller"&&mode==3;
   try{
    await Invoke(fixture.Calls[0]);await Invoke(fixture.Calls[1]);pending=Task.Run(()=>Invoke(fixture.Calls[2],caller.Token));await host.Entered.Task.WaitAsync(Bound);
    queued=Task.Run(()=>sibling.Invoke(new DmmReadAutoZeroRequest()));Require(SpinWait.SpinUntil(()=>board.Snapshot(key).Pending==1,Bound),"Sibling did not queue behind actual READ");
    if(busCancel)board.CancelBus(key);else if(stimulus=="caller")caller.Cancel();await Task.Delay(30);
    Require(host.Active==1&&board.Snapshot(key).Active&&host.Reads==1,"READ/provider/board ended before controlled drain");
    if(stimulus=="caller"&&mode==2)Require(worker!.Draining,"Canceled worker lost draining state");else Require(!pending.IsCompleted,"Provider returned before controlled drain");
    if(!busCancel)Require(!queued.IsCompleted,"Sibling overlapped held READ");
    host.Release.TrySetResult();Exception? failure=null;try{await pending.WaitAsync(Bound);}catch(Exception e){failure=e;}
    Require(failure is not null,"Failed/canceled READ returned a voltage");
    if(stimulus is "timeout" or "late" or "transport")Require(failure is DriverException d&&d.Kind==(stimulus=="transport"?DriverErrorKind.Transport:DriverErrorKind.Timeout),"Held transport failure changed kind: "+failure);
    else Require(failure is OperationCanceledException||failure is DriverException{Kind:DriverErrorKind.Cancelled},"Cancellation lost dispatched classification: "+failure);
    Require(SpinWait.SpinUntil(()=>host.Active==0&&!(worker?.Draining??false)&&!board.Snapshot(key).Active,Bound),"Provider/worker did not drain");
    Require(host.Ended==1&&(mode==0||(native?.RecoveryRequired??worker!.RecoveryRequired)),"Failed Poll did not quarantine after drain");
    if(busCancel){try{await queued.WaitAsync(Bound);throw new InvalidOperationException("Old-generation sibling ran");}catch(DriverException e){Require(e.Kind is DriverErrorKind.CancelledBeforeDispatch or DriverErrorKind.Cancelled,"Old generation kind");}queued=Task.Run(()=>sibling.Invoke(new DmmReadAutoZeroRequest()));}
    Require(!(await queued.WaitAsync(Bound)).IntoBoolean(),"Sibling did not resume after drain");
    async Task Refuse(CatalogRequest r,DriverErrorKind kind){var before=script.Events.Count;try{await Invoke(r);throw new InvalidOperationException("Expected explicit refusal");}catch(DriverException e){Require(e.Kind==kind,"Refusal changed kind: "+e);}Require(script.Events.Count==before,"Refusal performed I/O");}
    await Refuse(fixture.Calls[3],DriverErrorKind.SessionNeedsRecovery);Require(host.Reads==1&&host.Clears==0,"Implicit retry/recovery");
    await Invoke(fixture.Calls[4]);await Refuse(fixture.Calls[5],DriverErrorKind.InvalidArgument);await Refuse(fixture.Calls[6],DriverErrorKind.InvalidArgument);
    for(var i=7;i<fixture.Calls.Count;i++){var result=await Invoke(fixture.Calls[i]);if(i+1==fixture.Calls.Count)ProcedureProof.Compare(result,fixture.Expected!,"Explicit fresh Poll after drain");}
    Require(host.Reads==2&&host.Clears==1&&host.Active==0,"READ replay or recovery count");count++;
   }finally{
    host.Release.TrySetResult();if(pending is not null)try{await pending.WaitAsync(Bound);}catch(Exception e)when(e is DriverException or OperationCanceledException){}
    if(queued is not null)try{await queued.WaitAsync(Bound);}catch(DriverException){}
    if(sync is not null)sync.Close();if(native is not null)await native.CloseAsync();if(worker is not null)await worker.CloseAsync();sibling.Close();
   }
   script.AssertComplete();siblingScript.AssertComplete();if(mode>=2)script.AssertThreadAffinity();
  }
  Console.WriteLine("PASS actual 34401A held READ cancellation/board/timeout/transport/late drain and explicit requalification:"+count+" scenarios");
 }
}
