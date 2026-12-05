using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class ProcedureProof {
static void Require(bool condition,string message){if(!condition)throw new InvalidOperationException(message);}
internal static void Compare(CatalogReply actual,CatalogReply expected,string id){
 if(actual is CatalogReply.TimeTrace a&&expected is CatalogReply.TimeTrace b){Require(a.Value.NominalTimeS.SequenceEqual(b.Value.NominalTimeS)&&a.Value.Amplitudes.SequenceEqual(b.Value.Amplitudes),id+" time trace data");Require(a.Value with{NominalTimeS=b.Value.NominalTimeS,Amplitudes=b.Value.Amplitudes}==b.Value,id+" time trace metadata");return;}
 Require(Equals(actual,expected),id+" expected "+expected+" actual "+actual);
}
static (CatalogReply? Reply, DriverErrorKind? Error, int Exchanges)? Checkpoint(string id, int call)
{
    const string fixedDc = "keysight.34401a|P|fixed-dc-end-resumes-ordinary-read";
    const string longSweep = "keysight.hp3585b|P|sweep-long-parked-trace";
    const string positive = "keysight.hp3585b|P|positive-span-completed-time-trace-benign";
    return (id, call) switch
    {
        ("keysight.34401a|P|fixed-dc-clear-status-preserves-owned-polling", 2) => (null,DriverErrorKind.InvalidArgument,0),
        (fixedDc, 2) => (new CatalogReply.Numeric(new Quantity(0.0123, Unit.Volt)), null, 1),
        (fixedDc, 3) => (new CatalogReply.Numeric(new Quantity(0.0456, Unit.Volt)), null, 1),
        (fixedDc, 4) => (new CatalogReply.Empty(), null, 0),
        (longSweep, 2) => (new CatalogReply.State(false), null, 1),
        (longSweep, 3) or (positive, 2) => (new CatalogReply.State(true), null, 3),
        (longSweep, 4) or (positive, 4) => (new CatalogReply.State(true), null, 0),
        (longSweep, 5) => (null, DriverErrorKind.InvalidArgument, 1),
        (positive, 3) => (null, DriverErrorKind.InvalidArgument, 0),
        _ => null,
    };
}

public static async Task RunAsync(){var count=0;foreach(var mode in Enumerable.Range(0,4))foreach(var test in ProcedureDrivers.GeneratedCases.Create()){
 var id=test.Id.Split('|')[0];var endpoint=new Endpoint(id.Contains("hp5334",StringComparison.Ordinal)||id.Contains("hp3585",StringComparison.Ordinal)?"hpib":"scpi","procedure-fixture");var script=new Script(test.Script,new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true));var registry=new DriverRegistry([Factory(test.Id,endpoint,script)]);var candidate=new DeviceCandidate(endpoint,new());var select=new DriverSelection(DriverId:id);
 var sync=mode==0?registry.Open(candidate,select):null;var native=mode==1?await registry.OpenNativeAsync(candidate,select):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,select):null;
 async Task<CatalogReply> Invoke(CatalogRequest request)=>mode==0?sync!.Invoke(request):mode==1?await native!.InvokeAsync(request):mode==2?await worker!.InvokeAsync(request):worker!.Invoke(request);
 try{for(var i=0;i<test.Calls.Count;i++){var check=Checkpoint(test.Id,i);var before=script.Events.Count;CatalogReply? actual=null;DriverException? failure=null;try{actual=await Invoke(test.Calls[i]);}catch(DriverException e){failure=e;}var label=test.Id+" mode"+mode+" call"+i;if(check is {} cp){Require(script.Events.Count-before==cp.Exchanges,label+" exchange count");if(cp.Error is {} e)Require(failure?.Kind==e,label+" error "+failure);else{Require(failure is null,label+" unexpected "+failure);Compare(actual!,cp.Reply!,label);}continue;}if(i+1==test.Calls.Count&&test.ExpectedError is {} kind)Require(failure?.Kind==kind,label+" expected "+kind+" actual "+failure);else{if(failure is not null)throw new InvalidOperationException(label+": "+failure,failure);if(i+1==test.Calls.Count)Compare(actual!,test.Expected!,label);}}}
 finally{if(sync is not null)sync.Close();if(native is not null)await native.CloseAsync();if(worker is not null)await worker.CloseAsync();}
 script.AssertComplete();if(mode>=2)script.AssertThreadAffinity();count++;
}Console.WriteLine("PASS procedure registered scenarios: "+count);}
static IDriverFactory Factory(string test,Endpoint e,Script script){
 var id=test.Split('|')[0];
 if(id=="keysight.34401a"||id=="keysight.53132a")return new InstrumentComponents.Drivers.Keysight.QualifiedScpiFactory(id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent34401A:InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent53132A,[new(e,id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiRevision2Confirmed:InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiConfirmed)],script,script);
 if(id is "keysight.hp5334a" or "keysight.hp5334b")return new InstrumentComponents.Drivers.Keysight.Hp5334Factory(id.EndsWith('a')?InstrumentComponents.Drivers.Keysight.Hp5334Model.Hp5334A:InstrumentComponents.Drivers.Keysight.Hp5334Model.Hp5334B,InstrumentComponents.Drivers.Keysight.Hp5334Commissioning.NativeInternalGatingConfirmed,script,script);
 if(id=="keysight.hp3585b")return new InstrumentComponents.Drivers.Keysight.Hp3585Factory([new(e,InstrumentComponents.Drivers.Keysight.Hp3585Commissioning.QualifiedNativeTraceNormalModeConfirmed,TimeSpan.FromSeconds(180),!test.Contains("flag-disabled",StringComparison.Ordinal))],script,script,TimeSpan.FromSeconds(90));
 var relay=test.Contains("34937a",StringComparison.Ordinal)||test.Contains("no-eligible-mux",StringComparison.Ordinal);var digital=test.Contains("34950a",StringComparison.Ordinal);
 InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel[] switches=digital?[]:relay?new[]{(401u,(ushort)28),(402u,(ushort)29),(403u,(ushort)32)}.Select(p=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel(p.Item1,8,p.Item2,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34937A)).ToArray():new[]{(17u,(ushort)70),(230000u,(ushort)924),(8070u,(ushort)911),(47u,(ushort)36),(48u,(ushort)35),(51u,(ushort)914),(52u,(ushort)921)}.Select(p=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel(p.Item1,8,p.Item2,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A)).ToArray();
 return new InstrumentComponents.Drivers.Keysight.Hp34980Factory([new(e,new(InstrumentComponents.Drivers.Keysight.Hp34980Commissioning.NoAutonomousActionsConfirmed,switches,[],Clocks:digital?[new(510000,8)]:[],Counters:digital?[new(501,8,302)]:[],ChassisOpenAllAuthorized:test.Contains("flag-disabled",StringComparison.Ordinal)||test.Contains("no-eligible-mux",StringComparison.Ordinal),ChassisAnalogBusOpenAllAuthorized:test.Contains("abus-",StringComparison.Ordinal)&&!test.Contains("flag-disabled",StringComparison.Ordinal)))],script,script);
}
}
