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
        ("keysight.34401a|Q|ratio-recognized-refuses-then-read", 0) => (null,DriverErrorKind.InvalidArgument,1),
        ("keysight.34401a|P|fixed-dc-clear-status-preserves-owned-polling", 2) => (null,DriverErrorKind.InvalidArgument,0),
        (fixedDc, 2) => (new CatalogReply.Numeric(new Quantity(0.0123, Unit.Volt)), null, 1),
        (fixedDc, 3) => (new CatalogReply.Numeric(new Quantity(0.0456, Unit.Volt)), null, 1),
        (fixedDc, 4) => (new CatalogReply.Empty(), null, 0),
        (longSweep, 2) => (new CatalogReply.State(false), null, 1),
        (longSweep, 3) or (positive, 2) => (new CatalogReply.State(true), null, 3),
        (longSweep, 4) or (positive, 4) => (new CatalogReply.State(true), null, 0),
        (longSweep, 5) => (null, DriverErrorKind.InvalidArgument, 1),
        (positive, 3) => (null, DriverErrorKind.InvalidArgument, 0),
        ("keysight.hp5334a|P|no-status-conditioning-refuses-then-fresh-b", 0) => (null,DriverErrorKind.UnsupportedOperation, 0),
        ("keysight.hp5334a|P|no-status-conditioning-refuses-then-fresh-b", 1) => (new CatalogReply.Empty(),null, 0),
        ("keysight.hp5334b|P|no-status-conditioning-refuses-then-fresh-b", 0) => (null,DriverErrorKind.UnsupportedOperation, 0),
        ("keysight.hp5334b|P|no-status-conditioning-refuses-then-fresh-b", 1) => (new CatalogReply.Empty(),null, 0),
        ("keysight.hp3585b|P|high-z-unknown-dbm-marker-refuses-then-50-ohms", 1) => (null,DriverErrorKind.InvalidArgument, 2),
        ("keysight.hp3585b|P|high-z-unknown-dbm-marker-refuses-then-75-ohms", 1) => (null,DriverErrorKind.InvalidArgument, 2),
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 0) => (null,DriverErrorKind.Parse, 2),
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 1) => (null,DriverErrorKind.SessionNeedsRecovery, 0),
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 2) => (new CatalogReply.Empty(),null, 2),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 0) => (new CatalogReply.Empty(),null, 7),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 1) => (new CatalogReply.Empty(),null, 20),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 2) => (null,DriverErrorKind.Parse, 1),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 3) => (null,DriverErrorKind.SessionNeedsRecovery, 0),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 4) => (new CatalogReply.Empty(),null, 1),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 5) => (null,DriverErrorKind.InvalidArgument, 0),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 6) => (null,DriverErrorKind.InvalidArgument, 0),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 7) => (new CatalogReply.Empty(),null, 7),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 8) => (new CatalogReply.Empty(),null, 4),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 9) => (new CatalogReply.Empty(),null, 3),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 10) => (new CatalogReply.Empty(),null, 20),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 11) => (new CatalogReply.Numeric(new Quantity(-0.0256721,Unit.Volt)),null, 1),
        _ => null,
    };
}

public static async Task RunAsync(){var count=0;foreach(var mode in Enumerable.Range(0,4))foreach(var test in ProcedureDrivers.GeneratedCases.Create()){
 var id=test.Id.Split('|')[0];var endpoint=new Endpoint(id.Contains("hp5334",StringComparison.Ordinal)||id.Contains("hp3585",StringComparison.Ordinal)?"hpib":"scpi","procedure-fixture");var script=new Script(test.Script,new(65536,EndOfMessage:!test.Id.Contains("no-status-conditioning-",StringComparison.Ordinal),RawMessages:!test.Id.Contains("no-status-conditioning-",StringComparison.Ordinal),StatusByte:!test.Id.Contains("no-status-conditioning-",StringComparison.Ordinal),AddressedClear:true,BoundedQueries:true,ExclusiveSession:!test.Id.Contains("host-no-exclusive-capability",StringComparison.Ordinal)));var registry=new DriverRegistry([Factory(test.Id,endpoint,script)]);var candidate=new DeviceCandidate(endpoint,new());var select=new DriverSelection(DriverId:id);
 var sync=mode==0?registry.Open(candidate,select):null;var native=mode==1?await registry.OpenNativeAsync(candidate,select):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,select):null;
 var available=sync?.Operations??native?.Operations??worker!.Operations;
 if(test.Id.Contains("no-status-conditioning-",StringComparison.Ordinal)){Require(!available.Contains(Operation.CatalogCounterConfigureInput),"Missing status host advertised conditioning");Require(available.Contains(Operation.CatalogCounterMeasureFrequency),"Legacy frequency must remain available");}
 if(test.Id.Contains("host-no-exclusive-capability",StringComparison.Ordinal))foreach(var op in new[]{Operation.CatalogDmmBeginVoltageDcPolling,Operation.CatalogDmmPollVoltageDc,Operation.CatalogDmmEndVoltageDcPolling})Require(!available.Contains(op),"Nonexclusive host advertised owned polling");
 async Task<CatalogReply> Invoke(CatalogRequest request)=>mode==0?sync!.Invoke(request):mode==1?await native!.InvokeAsync(request):mode==2?await worker!.InvokeAsync(request):worker!.Invoke(request);
 try{for(var i=0;i<test.Calls.Count;i++){var check=Checkpoint(test.Id,i);var before=script.Events.Count;CatalogReply? actual=null;DriverException? failure=null;try{actual=await Invoke(test.Calls[i]);}catch(DriverException e){failure=e;}var label=test.Id+" mode"+mode+" call"+i;if(i+1==test.Calls.Count&&test.ExpectedError is(DriverErrorKind.Parse or DriverErrorKind.Device or DriverErrorKind.Timeout or DriverErrorKind.Transport)&&test.Calls[i] is not(DeviceClearRequest or AbortAndResetRequest)){var after=script.Events.Count;DriverException? follow=null;try{await Invoke(test.Calls[i]);}catch(DriverException e){follow=e;}Require(follow?.Kind==DriverErrorKind.SessionNeedsRecovery,label+" terminal failure follow-up");Require(script.Events.Count==after,label+" terminal failure replay");}if(check is {} cp){Require(script.Events.Count-before==cp.Exchanges,label+" exchange count");if(cp.Error is {} e)Require(failure?.Kind==e,label+" error "+failure);else{Require(failure is null,label+" unexpected "+failure);Compare(actual!,cp.Reply!,label);}continue;}if(i+1==test.Calls.Count&&test.ExpectedError is {} kind)Require(failure?.Kind==kind,label+" expected "+kind+" actual "+failure);else{if(failure is not null)throw new InvalidOperationException(label+": "+failure,failure);if(i+1==test.Calls.Count)Compare(actual!,test.Expected!,label);}}}
 finally{if(sync is not null)sync.Close();if(native is not null)await native.CloseAsync();if(worker is not null)await worker.CloseAsync();}
 script.AssertComplete();if(mode>=2)script.AssertThreadAffinity();count++;
}Console.WriteLine("PASS procedure registered scenarios: "+count);}
internal static IDriverFactory Factory(string test,Endpoint e,Script script,IScpiConnector? connector=null,IAsyncScpiConnector? asyncConnector=null){
 var id=test.Split('|')[0];
 if(id=="keysight.34401a"||id=="keysight.53132a")return new InstrumentComponents.Drivers.Keysight.QualifiedScpiFactory(id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent34401A:InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent53132A,[new(e,id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiRevision2Confirmed:InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiConfirmed)],connector??script,asyncConnector??script);
 if(id is "keysight.hp5334a" or "keysight.hp5334b")return new InstrumentComponents.Drivers.Keysight.Hp5334Factory(id.EndsWith('a')?InstrumentComponents.Drivers.Keysight.Hp5334Model.Hp5334A:InstrumentComponents.Drivers.Keysight.Hp5334Model.Hp5334B,InstrumentComponents.Drivers.Keysight.Hp5334Commissioning.NativeInternalGatingConfirmed,connector??script,asyncConnector??script);
 if(id=="keysight.hp3585b")return new InstrumentComponents.Drivers.Keysight.Hp3585Factory([new(e,InstrumentComponents.Drivers.Keysight.Hp3585Commissioning.QualifiedNativeTraceNormalModeConfirmed,TimeSpan.FromSeconds(180),!test.Contains("flag-disabled",StringComparison.Ordinal))],connector??script,asyncConnector??script,TimeSpan.FromSeconds(90));
 var relay=test.Contains("34937a",StringComparison.Ordinal)||test.Contains("no-eligible-mux",StringComparison.Ordinal);var digital=test.Contains("34950a",StringComparison.Ordinal);
 InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel[] switches=digital?[]:relay?new[]{(401u,(ushort)28),(402u,(ushort)29),(403u,(ushort)32)}.Select(p=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel(p.Item1,8,p.Item2,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34937A)).ToArray():new[]{(17u,(ushort)70),(230000u,(ushort)924),(8070u,(ushort)911),(47u,(ushort)36),(48u,(ushort)35),(51u,(ushort)914),(52u,(ushort)921)}.Select(p=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel(p.Item1,8,p.Item2,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A)).ToArray();
 return new InstrumentComponents.Drivers.Keysight.Hp34980Factory([new(e,new(InstrumentComponents.Drivers.Keysight.Hp34980Commissioning.NoAutonomousActionsConfirmed,switches,[],Clocks:digital?[new(510000,8)]:[],Counters:digital?[new(501,8,302)]:[],ChassisOpenAllAuthorized:test.Contains("flag-disabled",StringComparison.Ordinal)||test.Contains("no-eligible-mux",StringComparison.Ordinal),ChassisAnalogBusOpenAllAuthorized:test.Contains("abus-",StringComparison.Ordinal)&&!test.Contains("flag-disabled",StringComparison.Ordinal)))],connector??script,asyncConnector??script);
}
}
