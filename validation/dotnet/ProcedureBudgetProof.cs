using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class ProcedureBudgetProof {
 private static readonly TimeSpan Bound=TimeSpan.FromSeconds(6);
 private static void Require(bool ok,string message){if(!ok)throw new InvalidOperationException(message);}
 private sealed class Host(Script inner):IMessageIo,IAsyncMessageIo,IScpiConnector,IAsyncScpiConnector {
  internal readonly TaskCompletionSource Entered=new(TaskCreationOptions.RunContinuationsAsynchronously),Release=new(TaskCreationOptions.RunContinuationsAsynchronously);
  private IMessageIo? sync;private IAsyncMessageIo? native;
  public MessageCapabilities Capabilities=>sync?.Capabilities??native!.Capabilities;
  public IMessageIo Open(DriverOpenContext context){sync=inner.Open(context);return this;}
  public async ValueTask<IAsyncMessageIo> OpenAsync(DriverOpenContext context,CancellationToken ct=default){native=await inner.OpenAsync(context,ct);return this;}
  public void Write(string message)=>sync!.Write(message);
  public string Query(string message)=>sync!.Query(message);
  public byte[] QueryBytes(string message,int maxBytes){var bytes=sync!.QueryBytes(message,maxBytes);if(message=="D3,T4"){Entered.TrySetResult();Release.Task.WaitAsync(Bound).GetAwaiter().GetResult();}return bytes;}
  public byte ReadStatusByte(TimeSpan remaining)=>sync!.ReadStatusByte(remaining);
  public ValueTask WriteAsync(string message,CancellationToken ct=default)=>native!.WriteAsync(message,ct);
  public ValueTask<string> QueryAsync(string message,CancellationToken ct=default)=>native!.QueryAsync(message,ct);
  public async ValueTask<byte[]> QueryBytesAsync(string message,int maxBytes,CancellationToken ct=default){var bytes=await native!.QueryBytesAsync(message,maxBytes,ct);if(message=="D3,T4"){Entered.TrySetResult();await Release.Task.WaitAsync(Bound,ct);}return bytes;}
  public ValueTask<byte> ReadStatusByteAsync(TimeSpan remaining,CancellationToken ct=default)=>native!.ReadStatusByteAsync(remaining,ct);
  public void Dispose(){sync?.Dispose();native?.Dispose();}
 }
 internal static async Task RunAsync(){
  var original=ProcedureDrivers.GeneratedCases.Create().Single(c=>c.Id.EndsWith("|zero-span-fresh-high-z-dbv",StringComparison.Ordinal));
  (double? Request,double? Binding,double Factory,bool Expires)[] rows=[(.25,3,5,true),(3,.25,5,false),(null,.25,5,true),(null,3,.25,false),(null,null,.25,true)];
  foreach(var mode in Enumerable.Range(0,4))foreach(var row in rows){
   var tape=original.Script;if(row.Expires){var at=Array.FindIndex(tape.ToArray(),s=>s.Kind=="raw"&&s.Message=="D3,T4");Require(at>=0,"Independent D3 fixture missing");tape=tape.Take(at+1).Append(ScriptStep.Close()).ToArray();}
   var script=new Script(tape,new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true));var host=new Host(script);var board=new BusCoordinator();var key=new BusKey("budget-proof",0);board.RegisterBus(key);var endpoint=new Endpoint("hpib","held-d3");BusBinding[] routes=[new(endpoint,key,new(1))];
   var factory=new Hp3585Factory([new(endpoint,Hp3585Commissioning.QualifiedNativeTraceNormalModeConfirmed,row.Binding is {} b?TimeSpan.FromSeconds(b):null,true)],new CoordinatedConnector(host,board,routes),new CoordinatedAsyncConnector(host,board,routes),TimeSpan.FromSeconds(row.Factory));var registry=new DriverRegistry([factory]);var candidate=new DeviceCandidate(endpoint,new());var select=new DriverSelection(DriverId:"keysight.hp3585b");
   var sync=mode==0?registry.Open(candidate,select):null;var native=mode==1?await registry.OpenNativeAsync(candidate,select):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,select):null;using var caller=new CancellationTokenSource();
   async Task<CatalogReply> Invoke(CatalogRequest request)=>mode==0?sync!.Invoke(request,caller.Token):mode==1?await native!.InvokeAsync(request,caller.Token):mode==2?await worker!.InvokeAsync(request,caller.Token):worker!.Invoke(request);
   var task=Task.Run(async()=>{await Invoke(new SpectrumAnalyzerSetInputImpedanceRequest(1_000_000));return await Invoke(new SpectrumAnalyzerCaptureTimeTraceRequest(row.Request));});
   try{
    await host.Entered.Task.WaitAsync(Bound);await Task.Delay(400);Require(!task.IsCompleted&&board.Snapshot(key).Active,"Actual bounded raw transfer/board lease ended before drain");Require(!caller.IsCancellationRequested,"Operation budget must not cancel caller token");host.Release.TrySetResult();
    if(row.Expires){try{await task.WaitAsync(Bound);throw new InvalidOperationException("Expected operation budget expiry");}catch(DriverException e){Require(e.Kind==DriverErrorKind.Timeout,"Expected Timeout, got "+e.Kind);}var before=script.Events.Count;try{await Invoke(new SpectrumAnalyzerReadSweepCompleteRequest(null));throw new InvalidOperationException("Expected recovery refusal");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Expected quarantine");}Require(script.Events.Count==before,"Timed-out operation retried I/O");}
    else ProcedureProof.Compare(await task.WaitAsync(Bound),original.Expected!,"Actual budget precedence");
    Require(!board.Snapshot(key).Active,"Completed/drained operation retained board lease");
   }finally{host.Release.TrySetResult();try{await task.WaitAsync(Bound);}catch(DriverException){}if(sync is not null)sync.Close();if(native is not null)await native.CloseAsync();if(worker is not null)await worker.CloseAsync();}
   script.AssertComplete();
  }
  Console.WriteLine("PASS actual HP3585 request/binding/factory budget precedence and held-board drain:20 scenarios");
 }
}
