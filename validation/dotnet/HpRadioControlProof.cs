using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class HpRadioControlProof {
 static void Require(bool ok,string message){if(!ok)throw new InvalidOperationException(message);}
 sealed class Host(Script script):IScpiConnector,IAsyncScpiConnector,IMessageIo,IAsyncMessageIo {
  IMessageIo? sync;IAsyncMessageIo? native;readonly CancellationTokenSource cancel=new();
  internal int Armed,Completions,Failures;
  sealed class Lease(Host host):ITransactionLease {
   public IDisposable? Enter(){if(Interlocked.Exchange(ref host.Armed,0)==0)return null;host.cancel.Cancel();return InvocationCancellation.Enter(host.cancel.Token);}
   public void Complete()=>Interlocked.Increment(ref host.Completions);
   public void Fail()=>Interlocked.Increment(ref host.Failures);
   public void Dispose(){}
  }
  public MessageCapabilities Capabilities=>sync?.Capabilities??native!.Capabilities;
  public IMessageIo Open(DriverOpenContext c){sync=script.Open(c);return this;}
  public async ValueTask<IAsyncMessageIo> OpenAsync(DriverOpenContext c,CancellationToken ct=default){native=await script.OpenAsync(c,ct);return this;}
  public ITransactionLease BeginTransaction(bool recovery=false)=>new Lease(this);
  public ValueTask<ITransactionLease?> BeginTransactionAsync(bool recovery=false,CancellationToken ct=default)=>ValueTask.FromResult<ITransactionLease?>(new Lease(this));
  public void Write(string m)=>sync!.Write(m);
  public string Query(string m)=>sync!.Query(m);
  public string QueryBounded(string m,int n)=>sync!.QueryBounded(m,n);
  public ValueTask WriteAsync(string m,CancellationToken ct=default)=>native!.WriteAsync(m,ct);
  public ValueTask<string> QueryAsync(string m,CancellationToken ct=default)=>native!.QueryAsync(m,ct);
  public ValueTask<string> QueryBoundedAsync(string m,int n,CancellationToken ct=default)=>native!.QueryBoundedAsync(m,n,ct);
  public void Dispose(){sync?.Dispose();native?.Dispose();cancel.Dispose();}
 }
 internal static async Task RunAsync(){
  var count=0;
  foreach(var mode in Enumerable.Range(0,4))foreach(var model in new[]{HpRadioModel.Hp8920A,HpRadioModel.Hp8920B,HpRadioModel.Hp8921A}){
   var id=model switch{HpRadioModel.Hp8920A=>"keysight.hp8920a",HpRadioModel.Hp8920B=>"keysight.hp8920b",_=>"keysight.hp8921a"};
   var original=GeneratedDrivers.GeneratedCases.Create().Single(c=>c.Id==id+"|R:E:Standard:RfInOut:RfInOut|configure-enable-state-true");
   var script=new Script(original.Script,new(256,BoundedQueries:true,ExclusiveSession:true));var host=new Host(script);var endpoint=new Endpoint("hpib","radio-local-cancel");
   var configuration=new HpRadioConfiguration(model,model switch{HpRadioModel.Hp8920A=>"A.18.00",HpRadioModel.Hp8920B=>"B.06.00",_=>"A.15.00"},HpRadioAttenuator.Electronic,HpRadioInputPower.Standard,HpRadioSourcePort.RfInOut,HpRadioReceiverInput.RfInOut,HpRadioCommissioning.Confirmed);
   var registry=new DriverRegistry([new HpRadioFactory(model,[new(endpoint,configuration)],host,host)]);var candidate=new DeviceCandidate(endpoint,new());var select=new DriverSelection(DriverId:id);
   var sync=mode==0?registry.Open(candidate,select):null;var native=mode==1?await registry.OpenNativeAsync(candidate,select):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,select):null;
   Task<CatalogReply> Invoke(CatalogRequest r)=>mode==0?Task.FromResult(sync!.Invoke(r)):mode==1?native!.InvokeAsync(r):mode==2?worker!.InvokeAsync(r):Task.FromResult(worker!.Invoke(r));
   Exception? primary=null;try{
    await Invoke(original.Calls[0]);var before=script.Events.Count;var complete=host.Completions;Volatile.Write(ref host.Armed,1);
    DriverException? failure=null;try{await Invoke(new RfSignalGeneratorOutputStateQueryRequest());}catch(DriverException e){failure=e;}
    Require(failure?.Kind==DriverErrorKind.CancelledBeforeDispatch,id+" mode"+mode+" exact before-dispatch result: "+failure);
    Require(script.Events.Count==before&&host.Completions==complete&&host.Failures==0,"Untouched RF operation changed I/O/lease state");
    if(native is not null)Require(!native.RecoveryRequired,"Native RF handle quarantined");if(worker is not null)Require(!worker.RecoveryRequired&&!worker.Draining,"Worker RF handle did not retain clean state");
    await Invoke(original.Calls[1]);ProcedureProof.Compare(await Invoke(original.Calls[2]),original.Expected!,"RF configured intent after local cancellation");count++;
   }catch(Exception e){primary=e;Console.Error.WriteLine(id+" mode"+mode+" primary "+e+" events "+string.Join(";",script.Events));throw;}finally{try{sync?.Close();if(native is not null)await native.CloseAsync();if(worker is not null)await worker.CloseAsync();}catch(Exception e)when(primary is not null){Console.Error.WriteLine("Secondary RF proof cleanup: "+e.Message);}}
   script.AssertComplete();if(mode>=2)script.AssertThreadAffinity();
  }
  Console.WriteLine("PASS HP8920A/B/8921A configured intent survives untouched cancellation:"+count+" frontend scenarios");
 }
}
