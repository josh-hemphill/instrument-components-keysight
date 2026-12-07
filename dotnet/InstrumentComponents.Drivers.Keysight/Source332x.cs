using System.Collections.Frozen;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;
namespace InstrumentComponents.Drivers.Keysight;
public enum Source332xModel { Agilent33210A,Agilent33220A }
public enum Source332xCommissioning {Unknown,NormalModeOutputProgrammingAuthorized}
public sealed record Source332xBinding(Endpoint Endpoint,Source332xCommissioning Commissioning,bool ArbitraryOption002=false);
/// <summary>Explicit source programming. Output enabling and queue clearing are separate requests.</summary>
public sealed class Source332xFactory:IDriverFactory, IScpiFactoryInspection
{
    /// <summary>The finite catalog value that selects the 33210A/33220A high-impedance load setting.</summary>
    public const double HighImpedanceLoadOhms = 9.9e37;
    private readonly Source332xModel _model;private readonly FrozenDictionary<(string,string),bool> _routes;private readonly IScpiConnector _connector;private readonly IAsyncScpiConnector? _native;
    private static DriverException Bad()=>new(DriverErrorKind.InvalidArgument,"Setting outside model-qualified source contract");
    private static DriverException Parse()=>new(DriverErrorKind.Parse,"Malformed source reply");
    private static DriverException Device()=>new(DriverErrorKind.Device,"Source rejected setting or live guard failed");
    private static readonly IReadOnlySet<Operation> Supported=new[]{Operation.CatalogFunctionGeneratorSetWaveform,Operation.CatalogFunctionGeneratorSetFrequency,Operation.CatalogFunctionGeneratorSetAmplitude,Operation.CatalogFunctionGeneratorProgramAmplitude,Operation.CatalogFunctionGeneratorSetAmplitudeUnit,Operation.CatalogFunctionGeneratorReadAmplitude,Operation.CatalogFunctionGeneratorSetOffset,Operation.CatalogFunctionGeneratorReadOffset,Operation.CatalogFunctionGeneratorReadFrequency,Operation.CatalogFunctionGeneratorSetLoad,Operation.CatalogFunctionGeneratorOutputEnable,Operation.CatalogFunctionGeneratorSetDutyCycle,Operation.CatalogFunctionGeneratorSetPulseWidth,Operation.CatalogFunctionGeneratorSetPulseTransition,Operation.CatalogFunctionGeneratorSetPulseDutyCycle,Operation.CatalogFunctionGeneratorSetPulseHold,Operation.CatalogFunctionGeneratorReadPulseWidth,Operation.CatalogFunctionGeneratorSetRampSymmetry,Operation.CatalogFunctionGeneratorReadRampSymmetry,Operation.CatalogFunctionGeneratorSetSyncOutput,Operation.CatalogFunctionGeneratorSetOutputInverted,Operation.CatalogFunctionGeneratorSetBurstCount,Operation.CatalogFunctionGeneratorSetBurstState,Operation.CatalogFunctionGeneratorSetBurstTriggerSource,Operation.CatalogClearStatus,Operation.CatalogReset,Operation.CatalogQueryIdentity,Operation.CatalogDeviceClear,Operation.CatalogAbortAndReset}.ToFrozenSet();
    private static bool ValidEndpoint(Endpoint? endpoint) =>
        endpoint is not null && !string.IsNullOrWhiteSpace(endpoint.Scheme)
        && endpoint.Scheme.All(char.IsAscii) && endpoint.Scheme.Trim().Equals("scpi",StringComparison.OrdinalIgnoreCase)
        && !string.IsNullOrWhiteSpace(endpoint.Address);
    public Source332xFactory(Source332xModel model,IEnumerable<Source332xBinding> bindings,IScpiConnector connector,IAsyncScpiConnector? nativeConnector=null)
    {
        ArgumentNullException.ThrowIfNull(bindings);ArgumentNullException.ThrowIfNull(connector);if(!Enum.IsDefined(model))throw Bad();var copy=bindings.Take(4097).ToArray();if(copy.Length is 0 or >4096)throw Bad();var routes=new Dictionary<(string,string),bool>();
        foreach(var b in copy){if(b is null||!ValidEndpoint(b.Endpoint)||b.Commissioning!=Source332xCommissioning.NormalModeOutputProgrammingAuthorized||!routes.TryAdd(NativeMessages.Key(b.Endpoint),b.ArbitraryOption002))throw Bad();}
        _model=model;_routes=routes.ToFrozenDictionary();_connector=connector;_native=nativeConnector;
    }
    public DriverDescriptor Descriptor {get{var m=_model==Source332xModel.Agilent33210A?"33210A":"33220A";return new("keysight."+m.ToLowerInvariant(),DriverContract.Major,new[]{"Agilent Technologies","Keysight Technologies","Agilent","Keysight"}.Select(a=>new ExactIdentityRule("scpi",a,m)),Supported);}}
    public IReadOnlySet<ExecutionMode> ExecutionModes=>NativeMessages.Modes(_native is not null);
    private Core Selected(DriverOpenContext c){if(!ValidEndpoint(c.Candidate.Endpoint)||!_routes.TryGetValue(NativeMessages.Key(c.Candidate.Endpoint),out var arb)||!Enum.IsDefined(c.Ownership))throw Bad();if(c.RequiredOperations is {} required&&!required.IsSubsetOf(Supported))throw new DriverException(DriverErrorKind.UnsupportedOperation,"Source operation unavailable");return new(_model,arb);}
    public IReadOnlySet<Operation> InspectOperations(DriverOpenContext context, MessageCapabilities declared)
    {
        return MessageOperationInspection.Inspect(Selected(context), declared, context.RequiredOperations);
    }
    public IDeviceBackend Open(DriverOpenContext c){var core=Selected(c);return new MessageDevice(core,_connector.Open(c),c.Ownership);}
    public async ValueTask<IAsyncDeviceBackend> OpenNativeAsync(DriverOpenContext c,CancellationToken cancellationToken=default){cancellationToken.ThrowIfCancellationRequested();var core=Selected(c);var native=_native??throw new DriverException(DriverErrorKind.UnsupportedExecutionMode,"Native connector not configured");return new AsyncMessageDevice(core,await native.OpenAsync(c,cancellationToken).ConfigureAwait(false),c.Ownership);}
    private static double Number(string body){var v=QualifiedScpiFactory.Decimal(body);if(!double.IsFinite(v)||Math.Abs(v)>=9e36)throw Device();return v;}
    private static string Real(double value){var text=value.ToString("E16",System.Globalization.CultureInfo.InvariantCulture);var split=text.IndexOf('E');var exponent=int.Parse(text[(split+1)..],System.Globalization.CultureInfo.InvariantCulture);return text[..(split+1)]+(exponent<0?"-":"+")+Math.Abs(exponent).ToString("00",System.Globalization.CultureInfo.InvariantCulture);}
    private static string UnitToken(AmplitudeUnit unit)=>unit switch {AmplitudeUnit.Vpp=>"VPP",AmplitudeUnit.Vrms=>"VRMS",AmplitudeUnit.Dbm=>"DBM",_=>throw Bad()};
    private static MessageStep Query(string message,Func<string,CatalogReply?> decode)=>new(message,decode);
    private static MessageStep Exact(string command,string token)=>Query(command,b=>{string[] family=token switch {"VPP" or "VRMS" or "DBM"=>["VPP","VRMS","DBM"],"0" or "1"=>["0","1"],"WIDT" or "DCYC"=>["WIDT","DCYC"],"INV" or "NORM"=>["INV","NORM"],"IMM" or "EXT" or "BUS"=>["IMM","EXT","BUS"],_=>["SIN","SQU","RAMP","PULS","NOIS","DC","USER"]};if(!family.Contains(b))throw Parse();return b==token?null:throw Bad();});
    private static MessageStep Status()=>Query("*STB?",b=>{var text=b.StartsWith('+')?b[1..]:b;if(text.Length==0||text.Any(c=>!char.IsAsciiDigit(c))||!byte.TryParse(text,out var value))throw Parse();if((value&4)!=0)throw Bad();return null;});
    private static MessageStep Realized(string command,double expected)=>Query(command,b=>Number(b)==expected?null:throw Device());
    private static IEnumerable<MessageStep> Bounds(string root,double value)=>[Query(root+"? MIN",b=>value>=Number(b)?null:throw Bad()),Query(root+"? MAX",b=>value<=Number(b)?null:throw Bad())];
    private static IEnumerable<MessageStep> Setter(string root,double value)=>Bounds(root,value).Concat([new(root+" "+Real(value)),Realized(root+"?",value)]);
    private static MessageStep Numeric(string command,Unit unit)=>Query(command,b=>{var value=Number(b);if(unit==Unit.Percent&&(value<0||value>100))throw Device();return new CatalogReply.Numeric(new(value,unit));});
    private sealed class Core(Source332xModel model,bool arb):IMessageEngine
    {
        private AmplitudeUnit? _unit;private double _period;private string _shape="";
        public IReadOnlySet<Operation> Operations=>Supported;
        public MessageCapabilities Requirements(CatalogOperation op)=>new(op==CatalogOperation.DeviceClear?0:256,ExclusiveSession:true,AddressedClear:op is CatalogOperation.DeviceClear or CatalogOperation.AbortAndReset);
        public void Begin(CatalogRequest request){_unit=null;_period=0;_shape="";}
        private static MessageStep LoadDbm()=>Query(":OUTP:LOAD?",b=>{var load=QualifiedScpiFactory.Decimal(b);if(load==HighImpedanceLoadOhms)throw Bad();if(load<1||load>10000)throw Device();return null;});
        private void Amplitude(List<MessageStep> s,double value,AmplitudeUnit unit,double? tolerance=null)
        {
            if(!double.IsFinite(value)||unit!=AmplitudeUnit.Dbm&&value<=0)throw Bad();if(unit==AmplitudeUnit.Dbm)s.Add(LoadDbm());s.AddRange([Query(":FUNC?",b=>{if(b=="DC"||b=="USER"&&model==Source332xModel.Agilent33210A&&!arb)throw Bad();if(b is not("SIN" or "SQU" or "RAMP" or "PULS" or "NOIS" or "USER"))throw Parse();return null;}),Exact(":VOLT:UNIT?",UnitToken(unit))]);double? offset=null;s.Add(Query(":VOLT:OFFS?",b=>{offset=Number(b);return null;}));s.AddRange(Bounds(":VOLT",value));s.AddRange([new(":VOLT "+Real(value)+" "+UnitToken(unit)),tolerance is {} error?Query(":VOLT?",b=>{var actual=Number(b);if(unit!=AmplitudeUnit.Dbm&&actual<=0||Math.Abs(actual-value)>error)throw Device();return new CatalogReply.Amplitude(new(actual,unit));}):Realized(":VOLT?",value),Query(":VOLT:OFFS?",b=>Number(b)==offset?null:throw Device())]);
        }
        private void PulseGuards(List<MessageStep> s){s.AddRange([Exact(":FUNC?","PULS"),Query(":PULS:PER?",b=>{_period=Number(b);return null;})]);}
        private void Pulse(double width,double edge,bool duty)
        {
            var min=_period<=10?(model==Source332xModel.Agilent33210A?40e-9:20e-9):_period<100?200e-9:_period<1000||model==Source332xModel.Agilent33210A?2e-6:20e-6;
            var margin=8*2.220446049250313e-16*Math.Max(Math.Abs(_period),Math.Max(Math.Abs(width),Math.Abs(edge)));var edgeMin=model==Source332xModel.Agilent33210A?20e-9:5e-9;if(!double.IsFinite(edge)||edge<edgeMin||edge>100e-9||!double.IsFinite(_period)||_period<200e-9||_period>(model==Source332xModel.Agilent33210A?1000:2000))throw Device();if(!double.IsFinite(edge)||edge<edgeMin||edge>100e-9||!double.IsFinite(_period)||_period<200e-9||_period>(model==Source332xModel.Agilent33210A?1000:2000)||!double.IsFinite(width)||width<min||width>(model==Source332xModel.Agilent33210A?999.99:1999.99)||duty&&width-min<=margin||width-1.6*edge<=margin||_period-width-min<=margin||_period-width-1.6*edge<=margin)throw Bad();
        }
        private (double Min,double Max) FrequencyRange(string shape)
        {
            var ten=model==Source332xModel.Agilent33210A;return shape switch {"SIN" or "SQU"=>(ten?.001:1e-6,ten?1e7:2e7),"RAMP"=>(ten?.001:1e-6,ten?1e5:2e5),"PULS"=>(ten?.001:.0005,5e6),"USER" when !ten||arb=>(ten?.001:1e-6,ten?3e6:6e6),"NOIS" or "DC" or "USER"=>throw Bad(),_=>throw Parse()};
        }
        private void FrequencyIn(string shape,double value){var(min,max)=FrequencyRange(shape);if(value<min||value>max)throw Bad();}
        private static MessageStep When(Func<bool> condition,MessageStep step)=>step with{When=condition};
        private void FrequencySet(List<MessageStep> s,double hz)
        {
            var scale=model==Source332xModel.Agilent33210A?1e3:1e6;if(hz!=Math.Round(hz*scale)/scale)throw Bad();
            double duty=0,width=0,expectedWidth=0,expectedEdge=0;string hold="";
            s.AddRange([Query(":FUNC?",b=>{FrequencyIn(b,hz);_shape=b;return null;}),Exact(":BURS:STAT?","0"),When(()=>_shape=="SQU",Query(":FUNC:SQU:DCYC?",b=>{duty=Number(b);var low=hz<=(model==Source332xModel.Agilent33210A?5e6:1e7);if(duty<(low?20:40)||duty>(low?80:60))throw Bad();return null;})),When(()=>_shape=="PULS",Query(":PULS:PER?",b=>{_period=Number(b);return null;})),When(()=>_shape=="PULS",Query(":FUNC:PULS:HOLD?",b=>{if(b is not("WIDT" or "DCYC"))throw Parse();hold=b;return null;})),When(()=>_shape=="PULS",Query(":FUNC:PULS:WIDT?",b=>{width=Number(b);return null;})),When(()=>_shape=="PULS",Query(":FUNC:PULS:TRAN?",b=>{var edge=Number(b);expectedEdge=edge;try{Pulse(width,edge,false);}catch(DriverException){throw Device();}var old=_period;_period=1/hz;expectedWidth=hold=="WIDT"?width:width/old*_period;Pulse(expectedWidth,edge,hold=="DCYC");if(_period<=10&&Math.Abs(expectedWidth-Math.Round(expectedWidth*1e8)/1e8)>8*2.220446049250313e-16*Math.Abs(expectedWidth))throw Bad();return null;}))]);
            s.AddRange(Setter(":FREQ",hz));s.AddRange([When(()=>_shape=="SQU",Query(":FUNC:SQU:DCYC?",b=>Number(b)==duty?null:throw Device())),When(()=>_shape=="PULS",Query(":FUNC:PULS:WIDT?",b=>{var actual=Number(b);if(Math.Abs(actual-expectedWidth)>8*2.220446049250313e-16*Math.Max(Math.Abs(actual),Math.Abs(expectedWidth)))throw Device();return null;})),When(()=>_shape=="PULS",Query(":FUNC:PULS:TRAN?",b=>Number(b)==expectedEdge?null:throw Device()))]);
        }
        private void BurstGuards(List<MessageStep> s,uint? requested,bool immediate,bool triggeredOnly=false)
        {
            string mode="",shape="",trigger="";double frequency=0,period=0;
            s.AddRange([Query(":BURS:MODE?",b=>{if(b is not("TRIG" or "GAT"))throw Parse();if(triggeredOnly&&b!="TRIG")throw Bad();mode=b;return null;}),Query(":FUNC?",b=>{if(b is not("SIN" or "SQU" or "RAMP" or "PULS" or "NOIS" or "DC" or "USER"))throw Parse();var supported=b is "SIN" or "SQU" or "RAMP"||model==Source332xModel.Agilent33220A&&(b is "PULS" or "USER"||b=="NOIS"&&mode=="GAT");if(!supported)throw Bad();if(b!="NOIS")FrequencyRange(b);shape=b;return null;}),Query(":TRIG:SOUR?",b=>{if(b is not("IMM" or "BUS" or "EXT"))throw Parse();trigger=b;return null;}),When(()=>mode=="TRIG",Query(":FREQ?",b=>{frequency=Number(b);try{FrequencyIn(shape,frequency);}catch(DriverException){throw Device();}return null;})),When(()=>mode=="TRIG"&&(immediate||trigger=="IMM"),Query(":BURS:INT:PER?",b=>{period=Number(b);if(period<1e-6||period>500)throw Device();return null;})),Query(":BURS:NCYC?",b=>{var native=QualifiedScpiFactory.Decimal(b);if(native!=9.9e37&&(native<1||native>50000||native!=Math.Truncate(native)))throw Device();double? count=requested is {} n?n:native==9.9e37?null:native;if(immediate&&count is null)throw Bad();if(mode=="TRIG"&&count is {} c){if(shape is "SIN" or "SQU"&&frequency>(model==Source332xModel.Agilent33210A?3e6:6e6))throw Bad();if((immediate||trigger=="IMM")&&(frequency<.002001||period<=c/frequency+200e-9))throw Bad();}return null;})]);
            // Re-query the period after count programming to catch silent extension.
            if(requested is not null){s.Add(new(":BURS:NCYC "+requested.Value.ToString(System.Globalization.CultureInfo.InvariantCulture)));s.Add(Realized(":BURS:NCYC?",requested.Value));s.Add(When(()=>mode=="TRIG"&&trigger=="IMM",Query(":BURS:INT:PER?",b=>Number(b)==period?null:throw Device())));}
        }
        public IReadOnlyList<MessageStep> Prepare(CatalogRequest request)
        {
            if(request is DeviceClearRequest)return[new("",Action:InstrumentComponents.Scpi.Procedural.MessageAction.DeviceClear)];if(request is AbortAndResetRequest)return[new("",Action:InstrumentComponents.Scpi.Procedural.MessageAction.DeviceClear),new("*RST"),Exact("*OPC?","1")];if(request is ResetRequest)return[new("*RST"),Exact("*OPC?","1")];
            List<MessageStep> s=[Status()];switch(request){
                case FunctionGeneratorSetAmplitudeRequest p:if(p.Vpp<=0)throw Bad();Amplitude(s,p.Vpp,AmplitudeUnit.Vpp);break;
                case FunctionGeneratorProgramAmplitudeRequest p:Amplitude(s,p.Value,p.AmplitudeUnit,p.MaximumError);break;
                case FunctionGeneratorSetAmplitudeUnitRequest p:if(p.AmplitudeUnit==AmplitudeUnit.Dbm)s.Add(LoadDbm());s.AddRange([new(":VOLT:UNIT "+UnitToken(p.AmplitudeUnit)),Exact(":VOLT:UNIT?",UnitToken(p.AmplitudeUnit))]);break;
                case FunctionGeneratorReadAmplitudeRequest:s.AddRange([Query(":VOLT:UNIT?",b=>{_unit=b switch{"VPP"=>AmplitudeUnit.Vpp,"VRMS"=>AmplitudeUnit.Vrms,"DBM"=>AmplitudeUnit.Dbm,_=>throw Parse()};return null;}),Query(":VOLT?",b=>{var v=Number(b);var u=_unit??throw Parse();if(u!=AmplitudeUnit.Dbm&&v<=0)throw Device();return new CatalogReply.Amplitude(new(v,u));})]);break;
                case FunctionGeneratorSetFrequencyRequest p:FrequencySet(s,p.Hz);break;
                case FunctionGeneratorReadFrequencyRequest:s.AddRange([Query(":FUNC?",b=>{FrequencyRange(b);_shape=b;return null;}),Query(":FREQ?",b=>{var value=Number(b);try{FrequencyIn(_shape,value);}catch(DriverException){throw Device();}return new CatalogReply.Numeric(new(value,Unit.Hertz));})]);break;
                case FunctionGeneratorSetOffsetRequest p:string? amplitudeUnit=null;double beforeAmplitude=0;s.AddRange([Query(":VOLT:UNIT?",b=>{if(b is not("VPP" or "VRMS" or "DBM"))throw Parse();amplitudeUnit=b;return null;}),Query(":VOLT?",b=>{beforeAmplitude=Number(b);return null;})]);s.AddRange(Setter(":VOLT:OFFS",p.Volts));s.AddRange([Query(":VOLT:UNIT?",b=>{if(b is not("VPP" or "VRMS" or "DBM"))throw Parse();return b==amplitudeUnit?null:throw Device();}),Query(":VOLT?",b=>Number(b)==beforeAmplitude?null:throw Device())]);break;case FunctionGeneratorReadOffsetRequest:s.Add(Numeric(":VOLT:OFFS?",Unit.Volt));break;
                case FunctionGeneratorSetLoadRequest p:
                    if(p.Ohms==HighImpedanceLoadOhms)
                        s.AddRange([new(":OUTP:LOAD INF"),Query(":OUTP:LOAD?",b=>QualifiedScpiFactory.Decimal(b)==HighImpedanceLoadOhms?null:throw Device())]);
                    else if(p.Ohms is >=1 and <=10000)
                        s.AddRange([new(":OUTP:LOAD "+Real(p.Ohms)),Realized(":OUTP:LOAD?",p.Ohms)]);
                    else throw Bad();
                    break;
                case FunctionGeneratorSetWaveformRequest p:var token=p.Waveform switch {Waveform.Sine=>"SIN",Waveform.Square=>"SQU",Waveform.Ramp=>"RAMP",Waveform.Pulse=>"PULS",Waveform.Noise=>"NOIS",Waveform.Dc=>"DC",_=>throw Bad()};s.AddRange([new(":FUNC "+token),Exact(":FUNC?",token)]);break;
                case FunctionGeneratorSetDutyCycleRequest p:if(p.Percent<20||p.Percent>80)throw Bad();s.AddRange([Exact(":FUNC?","SQU"),Query(":FREQ?",b=>{var f=Number(b);try{FrequencyIn("SQU",f);}catch(DriverException){throw Device();}var low=f<=(model==Source332xModel.Agilent33210A?5e6:1e7);if(p.Percent<(low?20:40)||p.Percent>(low?80:60))throw Bad();return null;})]);s.AddRange(Setter(":FUNC:SQU:DCYC",p.Percent));break;
                case FunctionGeneratorSetRampSymmetryRequest p:if(p.Percent<0||p.Percent>100)throw Bad();s.Add(Exact(":FUNC?","RAMP"));s.AddRange(Setter(":FUNC:RAMP:SYMM",p.Percent));break;
                case FunctionGeneratorReadRampSymmetryRequest:s.AddRange([Exact(":FUNC?","RAMP"),Numeric(":FUNC:RAMP:SYMM?",Unit.Percent)]);break;
                case FunctionGeneratorSetPulseWidthRequest p:if(p.Seconds<=0)throw Bad();PulseGuards(s);s.Add(Query(":FUNC:PULS:TRAN?",b=>{if(_period<=10&&p.Seconds!=Math.Round(p.Seconds*1e8)/1e8)throw Bad();Pulse(p.Seconds,Number(b),false);return null;}));s.AddRange(Setter(":FUNC:PULS:WIDT",p.Seconds));break;
                case FunctionGeneratorSetPulseDutyCycleRequest p:if(p.Percent<=0||p.Percent>=100)throw Bad();PulseGuards(s);s.Add(Query(":FUNC:PULS:TRAN?",b=>{Pulse(_period*p.Percent/100,Number(b),true);return null;}));s.AddRange(Setter(":FUNC:PULS:DCYC",p.Percent));break;
                case FunctionGeneratorSetPulseTransitionRequest p:if(p.Seconds<(model==Source332xModel.Agilent33210A?20e-9:5e-9)||p.Seconds>100e-9)throw Bad();PulseGuards(s);s.Add(Query(":FUNC:PULS:WIDT?",b=>{Pulse(Number(b),p.Seconds,false);return null;}));s.AddRange(Setter(":FUNC:PULS:TRAN",p.Seconds));break;
                case FunctionGeneratorReadPulseWidthRequest:PulseGuards(s);double edge=0;s.AddRange([Query(":FUNC:PULS:TRAN?",b=>{edge=Number(b);return null;}),Query(":FUNC:PULS:WIDT?",b=>{var actual=Number(b);try{Pulse(actual,edge,false);}catch(DriverException){throw Device();}return new CatalogReply.Numeric(new(actual,Unit.Second));})]);break;
                case FunctionGeneratorSetPulseHoldRequest p:var hold=p.Mode switch{PulseHoldMode.Width=>"WIDT",PulseHoldMode.DutyCycle=>"DCYC",_=>throw Bad()};s.AddRange([Exact(":FUNC?","PULS"),new(":FUNC:PULS:HOLD "+hold),Exact(":FUNC:PULS:HOLD?",hold)]);break;
                case FunctionGeneratorOutputEnableRequest or FunctionGeneratorSetSyncOutputRequest:
                    var(root,on)=request switch{FunctionGeneratorOutputEnableRequest p=>(":OUTP",p.Enabled),FunctionGeneratorSetSyncOutputRequest p=>(":OUTP:SYNC",p.Enabled),_ =>throw Bad()};s.AddRange([new(root+" "+(on?"ON":"OFF")),Exact(root+"?",on?"1":"0")]);break;
                case FunctionGeneratorSetOutputInvertedRequest p:var polarity=p.Inverted?"INV":"NORM";s.AddRange([new(":OUTP:POL "+polarity),Exact(":OUTP:POL?",polarity)]);break;
                case FunctionGeneratorSetBurstCountRequest p:if(p.Count is <1 or >50000)throw Bad();BurstGuards(s,p.Count,false);break;
                case FunctionGeneratorSetBurstStateRequest p:if(p.Enabled)BurstGuards(s,null,false);s.AddRange([new(":BURS:STAT "+(p.Enabled?"ON":"OFF")),Exact(":BURS:STAT?",p.Enabled?"1":"0")]);break;
                case FunctionGeneratorSetBurstTriggerSourceRequest p:if(p.Source is not("IMM" or "EXT" or "BUS"))throw Bad();BurstGuards(s,null,p.Source=="IMM",true);s.AddRange([new(":TRIG:SOUR "+p.Source),Exact(":TRIG:SOUR?",p.Source)]);break;
                case QueryIdentityRequest:return[Query("*IDN?",b=>{var fields=b.Split(',');var expected=model==Source332xModel.Agilent33210A?"33210A":"33220A";if(fields.Length!=4||fields.Any(string.IsNullOrEmpty)||!new[]{"Agilent Technologies","Keysight Technologies","Agilent","Keysight"}.Contains(fields[0],StringComparer.OrdinalIgnoreCase)||!fields[1].Equals(expected,StringComparison.OrdinalIgnoreCase))throw Parse();return new CatalogReply.Identity(new(fields[0],fields[1],fields[2],fields[3]));})];
                case ClearStatusRequest:return[new("*CLS"),Status()];case ResetRequest:s.Add(new("*RST"));break;
                default:throw new DriverException(DriverErrorKind.UnsupportedOperation,"Unsupported source operation");
            }s.Add(Status());return s;
        }
    }
}
