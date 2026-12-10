using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class ExtendedProof {
static void Compare(CatalogReply actual,CatalogReply expected,string id){
 if(actual is CatalogReply.Waveform a&&expected is CatalogReply.Waveform e){Require(a.Value.Representation==e.Value.Representation&&a.Value.EnvelopeBinDurationS==e.Value.EnvelopeBinDurationS,id+" waveform shape");Require(a.Value.TimeS.Count==e.Value.TimeS.Count&&a.Value.Volts.Count==e.Value.Volts.Count,id+" waveform size");Require(a.Value.TimeS.Zip(e.Value.TimeS).All(p=>Math.Abs(p.First-p.Second)<=1e-18),id+" calibrated time");Require(a.Value.Volts.Zip(e.Value.Volts).All(p=>Math.Abs(p.First-p.Second)<=1e-12),id+" calibrated volts");return;}
 if(actual is CatalogReply.Capture a1&&expected is CatalogReply.Capture b1){Require(a1.Value.FrequencyHz.SequenceEqual(b1.Value.FrequencyHz)&&a1.Value.Amplitudes.SequenceEqual(b1.Value.Amplitudes),id+" capture values");Require(a1.Value with{FrequencyHz=b1.Value.FrequencyHz,Amplitudes=b1.Value.Amplitudes}==b1.Value,id+" capture metadata");return;}
 if(actual is CatalogReply.Spectrum x&&expected is CatalogReply.Spectrum y){Require(x.Value.FrequencyHz.SequenceEqual(y.Value.FrequencyHz)&&x.Value.AmplitudeDbm.SequenceEqual(y.Value.AmplitudeDbm),id+" spectrum values");Require(x.Value with{FrequencyHz=y.Value.FrequencyHz,AmplitudeDbm=y.Value.AmplitudeDbm}==y.Value,id+" spectrum metadata");return;}
 Require(Equals(actual,expected),id+" expected "+expected+" actual "+actual);
}
static void Require(bool value,string message){if(!value)throw new InvalidOperationException(message);}
static void Check(CatalogReply? value,DriverException? error,CatalogCase test,bool last){if(!last){if(error is not null)throw new InvalidOperationException(test.Id+" setup: "+error,error);return;}if(test.ExpectedError is {} kind){Require(error?.Kind==kind,test.Id+" expected "+kind+" actual "+error);return;}if(error is not null)throw new InvalidOperationException(test.Id+": "+error,error);Compare(value!,test.Expected!,test.Id);}
public static async Task RunAsync(){
await GapProof.RunAsync();
await GapGuardHealth();
PassiveSourceRegistration();
AddressAdmission();
await ReadOnlyRefusalHealth();
await CounterExclusiveAdmission();
var verified=0;var faults=0;
foreach(var mode in new[]{"sync","native","worker","worker-sync"})foreach(var (test,injected) in Cases()){
 var observedFailure=false;var id=test.Id.Split('|')[0];var endpoint=new Endpoint(id.Contains("hp3585",StringComparison.Ordinal)?"hpib":"scpi","manual-fixture");var script=new Script(test.Script,new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true));var factory=Factory(id,endpoint,script);var registry=new DriverRegistry([factory]);var candidate=new DeviceCandidate(endpoint,new());var selection=new DriverSelection(DriverId:id);
 if(mode=="sync"){var handle=registry.Open(candidate,selection);for(var i=0;i<test.Calls.Count;i++){CatalogReply? value=null;DriverException? error=null;try{value=handle.Invoke(test.Calls[i]);}catch(DriverException e){error=e;}if(injected&&error is not null){Require(error.Kind==DriverErrorKind.Timeout,test.Id+" injected failure: "+error);observedFailure=true;break;}Check(value,error,test,i+1==test.Calls.Count);}handle.Close();}
 else if(mode=="native"){var handle=await registry.OpenNativeAsync(candidate,selection);for(var i=0;i<test.Calls.Count;i++){CatalogReply? value=null;DriverException? error=null;try{value=await handle.InvokeAsync(test.Calls[i]);}catch(DriverException e){error=e;}if(injected&&error is not null){Require(error.Kind==DriverErrorKind.Timeout,test.Id+" injected failure: "+error);observedFailure=true;break;}Check(value,error,test,i+1==test.Calls.Count);}await handle.CloseAsync();}
 else{var handle=await registry.OpenWorkerAsync(candidate,selection);for(var i=0;i<test.Calls.Count;i++){CatalogReply? value=null;DriverException? error=null;try{value=mode=="worker"?await handle.InvokeAsync(test.Calls[i]):handle.Invoke(test.Calls[i]);}catch(DriverException e){error=e;}if(injected&&error is not null){Require(error.Kind==DriverErrorKind.Timeout,test.Id+" injected failure: "+error);observedFailure=true;break;}Check(value,error,test,i+1==test.Calls.Count);}await handle.CloseAsync();script.AssertThreadAffinity();}
 Require(!injected||observedFailure,test.Id+" missing injected failure");script.AssertComplete();verified++;if(injected)faults++;if(!injected)Console.WriteLine("PASS "+mode+" "+test.Id);
}
Console.WriteLine($"PASS extended registered scenarios: {verified}, injected timeouts: {faults}");
}
static IEnumerable<(CatalogCase,bool)> Cases(){foreach(var test in ExtendedDrivers.GeneratedCases.Create().Concat(GapDrivers.GeneratedCases.Create())){yield return(test,false);if(test.ExpectedError is not null)continue;for(var i=0;i<test.Script.Count;i++){var step=test.Script[i];if(step.Kind is not("write" or "query" or "raw" or "status" or "clear"))continue;yield return(test with{Id=test.Id+"|timeout-"+i,Script=test.Script.Take(i).Append(step with{Failure=DriverErrorKind.Timeout}).Append(ScriptStep.Close()).ToArray()},true);}}}
static async Task GapGuardHealth(){
 foreach(var test in GapDrivers.GeneratedCases.Create().Where(c=>c.Id.Split('|')[^1] is
  "legacy-dbv-refused-SpectrumAnalyzerFetchTrace" or "marker-uncalibrated-I1-dBm"
  or "marker-relative-A-minus-B" or "marker-linear-voltage" or "marker-missing-unit"))foreach(var mode in Enumerable.Range(0,4)){
  var recovery=test.ExpectedError==DriverErrorKind.Device?new[]{new ScriptStep("clear"),new ScriptStep("status",Response:"0")}:Array.Empty<ScriptStep>();
  var steps=test.Script.Take(test.Script.Count-1).Concat(recovery).Concat(new[]{new ScriptStep("status",Response:"0"),new ScriptStep("write","I2"),new ScriptStep("status",Response:"0"),ScriptStep.Close()});
  var script=new Script(steps,new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true));var endpoint=new Endpoint("hpib","guard-health");var registry=new DriverRegistry([Factory("keysight.hp3585b",endpoint,script)]);var candidate=new DeviceCandidate(endpoint,new());var select=new DriverSelection(DriverId:"keysight.hp3585b");
  var sync=mode==0?registry.Open(candidate,select):null;var native=mode==1?await registry.OpenNativeAsync(candidate,select):null;var worker=mode>=2?await registry.OpenWorkerAsync(candidate,select):null;
  Task<CatalogReply> Invoke(CatalogRequest r)=>mode==0?Task.FromResult(sync!.Invoke(r)):mode==1?native!.InvokeAsync(r):mode==2?worker!.InvokeAsync(r):Task.FromResult(worker!.Invoke(r));
  try{foreach(var request in test.Calls.Take(test.Calls.Count-1))await Invoke(request);try{await Invoke(test.Calls.Last());throw new InvalidOperationException("Guard accepted");}catch(DriverException e){Require(e.Kind==test.ExpectedError,"Guard kind");}
   if(test.ExpectedError==DriverErrorKind.Device){try{await Invoke(new SpectrumAnalyzerSetInputImpedanceRequest(50));throw new InvalidOperationException("Uncertain session reused");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Post-write marker quarantine");}await Invoke(new DeviceClearRequest());}
   await Invoke(new SpectrumAnalyzerSetInputImpedanceRequest(50));}
  finally{if(sync is not null)sync.Close();else if(native is not null)await native.CloseAsync();else await worker!.CloseAsync();}
  script.AssertComplete();if(mode>=2)script.AssertThreadAffinity();
 }
 Console.WriteLine("PASS read-only refusals stay usable and post-write marker failures require clear across four frontends");
}
static IDriverFactory Factory(string id,Endpoint e,Script script){
 if(id=="keysight.34401a"||id=="keysight.53132a")return new InstrumentComponents.Drivers.Keysight.QualifiedScpiFactory(id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent34401A:InstrumentComponents.Drivers.Keysight.QualifiedScpiModel.Agilent53132A,[new(e,id=="keysight.34401a"?InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiRevision2Confirmed:InstrumentComponents.Drivers.Keysight.QualifiedScpiCommissioning.GpibScpiConfirmed)],script,script);
 if(id=="keysight.hp3585b")return new InstrumentComponents.Drivers.Keysight.Hp3585Factory([new(e,InstrumentComponents.Drivers.Keysight.Hp3585Commissioning.QualifiedNativeTraceNormalModeConfirmed)],script,script);
 if(id=="keysight.34980a"){var channels=Enumerable.Range(1,65).Concat(new[]{911,924}).Select(n=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel((uint)(8000+n),8,(ushort)n,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A)).Concat(Enumerable.Range(1,32).Select(n=>new InstrumentComponents.Drivers.Keysight.Hp34980SwitchChannel((uint)(7000+n),7,(ushort)n,InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34937A))).ToArray();return new InstrumentComponents.Drivers.Keysight.Hp34980Factory([new(e,new(InstrumentComponents.Drivers.Keysight.Hp34980Commissioning.NoAutonomousActionsConfirmed,channels,[],[new(3,3)],[new(3301,3,301)],true))],script,script);}
 return new InstrumentComponents.Drivers.Keysight.Source332xFactory(id=="keysight.33210a"?InstrumentComponents.Drivers.Keysight.Source332xModel.Agilent33210A:InstrumentComponents.Drivers.Keysight.Source332xModel.Agilent33220A,[new(e,InstrumentComponents.Drivers.Keysight.Source332xCommissioning.NormalModeOutputProgrammingAuthorized)],script,script);
}
static void PassiveSourceRegistration(){
 var script=new Script([]);var endpoint=new Endpoint("scpi","manual-fixture");
 IDriverFactory[] replacements=[new InstrumentComponents.Drivers.Keysight.Source332xFactory(InstrumentComponents.Drivers.Keysight.Source332xModel.Agilent33210A,[new(endpoint,InstrumentComponents.Drivers.Keysight.Source332xCommissioning.NormalModeOutputProgrammingAuthorized)],script),new InstrumentComponents.Drivers.Keysight.Source332xFactory(InstrumentComponents.Drivers.Keysight.Source332xModel.Agilent33220A,[new(endpoint,InstrumentComponents.Drivers.Keysight.Source332xCommissioning.NormalModeOutputProgrammingAuthorized)],script)];
 try{InstrumentComponents.Drivers.Keysight.Drivers.Compose([],new[]{replacements[0],replacements[0]});throw new InvalidOperationException("Duplicate replacement accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.DriverContractViolation,"Duplicate replacement kind");}
 var registry=new DriverRegistry(InstrumentComponents.Drivers.Keysight.Drivers.Compose(InstrumentComponents.Drivers.Keysight.Drivers.Factories(script),replacements));
 foreach(var model in new[]{"33210a","33220A"})foreach(var maker in new[]{"AGILENT TECHNOLOGIES","Agilent","keysight technologies","KEYSIGHT"})Require(registry.Select(new(endpoint,new(maker,model))).DriverId=="keysight."+model.ToLowerInvariant(),"Passive manufacturer/model alias");
 Require(script.Opens==0,"Passive selection opened IO");script.AssertComplete();
}

static void AddressAdmission(){
 var script=new Script([]);
 static void Invalid(Action action){try{action();throw new InvalidOperationException("Address accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.InvalidArgument,"Address error kind");}}
 for(byte slot=1;slot<=8;slot++){var a=InstrumentComponents.Drivers.Keysight.Hp34980Address.FromSlotNotation(slot,"s911");Require(a==InstrumentComponents.Drivers.Keysight.Hp34980Address.FromNative((uint)(1000*slot+911)),"Native/manual notation");Require(a.Slot==slot&&a.Local==911,"Address components");}
 foreach(var n in new uint[]{0,999,1000,9000,uint.MaxValue})Invalid(()=>InstrumentComponents.Drivers.Keysight.Hp34980Address.FromNative(n));
 foreach(var text in new[]{"","s","s0","s1000","s-1","s911;*RST","s91１"," s911","s911 "})Invalid(()=>InstrumentComponents.Drivers.Keysight.Hp34980Address.FromSlotNotation(8,text));
 foreach(var slot in new byte[]{0,9,255})Invalid(()=>InstrumentComponents.Drivers.Keysight.Hp34980Address.FromSlot(slot,911));
 Invalid(()=>default(InstrumentComponents.Drivers.Keysight.Hp34980Address).Switch(InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A));
 var physical=InstrumentComponents.Drivers.Keysight.Hp34980Address.FromNative(8911);var config=new InstrumentComponents.Drivers.Keysight.Hp34980Configuration(InstrumentComponents.Drivers.Keysight.Hp34980Commissioning.NoAutonomousActionsConfirmed,[physical.Switch(InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A,1),physical.Switch(InstrumentComponents.Drivers.Keysight.Hp34980Module.Hp34922A,2)],[]);
 Invalid(()=>new InstrumentComponents.Drivers.Keysight.Hp34980Factory([new(new("scpi","address-admission"),config)],script));Require(script.Opens==0,"Address validation opened IO");script.AssertComplete();
}

static async Task CounterExclusiveAdmission(){
 foreach(var mode in Enumerable.Range(0,4)){
  var script=new Script([ScriptStep.Close()]);var endpoint=new Endpoint("scpi","exclusive-admission");var registry=new DriverRegistry([Factory("keysight.53132a",endpoint,script)]);var candidate=new DeviceCandidate(endpoint,new());var selection=new DriverSelection(DriverId:"keysight.53132a");
  if(mode==0){var h=registry.Open(candidate,selection);try{h.Invoke(new CounterMeasureFrequencyRequest());throw new InvalidOperationException("Nonexclusive counter accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.UnsupportedOperation,"Exclusive host kind");}h.Close();}
  else if(mode==1){var h=await registry.OpenNativeAsync(candidate,selection);try{await h.InvokeAsync(new CounterMeasureFrequencyRequest());throw new InvalidOperationException("Nonexclusive counter accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.UnsupportedOperation,"Exclusive host kind");}await h.CloseAsync();}
  else{var h=await registry.OpenWorkerAsync(candidate,selection);try{if(mode==2)await h.InvokeAsync(new CounterMeasureFrequencyRequest());else h.Invoke(new CounterMeasureFrequencyRequest());throw new InvalidOperationException("Nonexclusive counter accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.UnsupportedOperation,"Exclusive host kind");}await h.CloseAsync();script.AssertThreadAffinity();}
  script.AssertComplete();Require(script.Opens==1&&script.Closes==1,"Exclusive admission lifetime");
 }
}
static async Task ReadOnlyRefusalHealth(){
 foreach(var test in ExtendedDrivers.GeneratedCases.Create().Where(c=>c.Id.Contains("|X|guard-",StringComparison.Ordinal)||(c.Id.Contains("|X|load-",StringComparison.Ordinal)&&c.ExpectedError is not null)||c.Id.EndsWith("pulse-frequency-edge-drift",StringComparison.Ordinal)||c.Id.EndsWith("burst-immediate-infinite-rejected",StringComparison.Ordinal)||c.Id.EndsWith("burst-gated-source-reject-IMM",StringComparison.Ordinal)||c.Id.EndsWith("manual-point-out-of-span",StringComparison.Ordinal)))foreach(var mode in Enumerable.Range(0,4)){
  var expected=test.ExpectedError!.Value;var dirty=expected is DriverErrorKind.Parse or DriverErrorKind.Device;
  var id=test.Id.Split('|')[0];var model=id=="keysight.33210a"?"33210A":"33220A";var hp=id=="keysight.hp3585b";var success=hp?ExtendedDrivers.GeneratedCases.Create().Single(c=>c.Id=="keysight.hp3585b|X|manual-point"):null;CatalogRequest followup=hp?success!.Calls[0]:new QueryIdentityRequest();var steps=test.Script.Take(test.Script.Count-1).Concat(dirty?new[]{new ScriptStep("clear")}:Array.Empty<ScriptStep>()).Concat(hp?success!.Script.Take(success.Script.Count-1):new[]{ScriptStep.Query("*IDN?","Agilent Technologies,"+model+",SN,1")}).Append(ScriptStep.Close());var script=new Script(steps,new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true));var endpoint=new Endpoint(hp?"hpib":"scpi","manual-fixture");var registry=new DriverRegistry([Factory(id,endpoint,script)]);var candidate=new DeviceCandidate(endpoint,new());var selection=new DriverSelection(DriverId:id);
  if(mode==0){var h=registry.Open(candidate,selection);try{h.Invoke(test.Calls[0]);throw new InvalidOperationException("Burst refusal missing");}catch(DriverException e){Require(e.Kind==expected,"Guard error kind");}if(dirty){try{h.Invoke(followup);throw new InvalidOperationException("Quarantine missing");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Quarantine kind");}h.Invoke(new DeviceClearRequest());}h.Invoke(followup);h.Close();}
  else if(mode==1){var h=await registry.OpenNativeAsync(candidate,selection);try{await h.InvokeAsync(test.Calls[0]);throw new InvalidOperationException("Burst refusal missing");}catch(DriverException e){Require(e.Kind==expected,"Guard error kind");}if(dirty){try{await h.InvokeAsync(followup);throw new InvalidOperationException("Quarantine missing");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Quarantine kind");}await h.InvokeAsync(new DeviceClearRequest());}await h.InvokeAsync(followup);await h.CloseAsync();}
  else{var h=await registry.OpenWorkerAsync(candidate,selection);try{if(mode==2)await h.InvokeAsync(test.Calls[0]);else h.Invoke(test.Calls[0]);throw new InvalidOperationException("Burst refusal missing");}catch(DriverException e){Require(e.Kind==expected,"Guard error kind");}if(dirty){try{if(mode==2)await h.InvokeAsync(followup);else h.Invoke(followup);throw new InvalidOperationException("Quarantine missing");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Quarantine kind");}if(mode==2)await h.InvokeAsync(new DeviceClearRequest());else h.Invoke(new DeviceClearRequest());}if(mode==2)await h.InvokeAsync(followup);else h.Invoke(followup);await h.CloseAsync();script.AssertThreadAffinity();}
  script.AssertComplete();Require(script.Opens==1&&script.Closes==1,"Burst lifetime");
 }
}
}
