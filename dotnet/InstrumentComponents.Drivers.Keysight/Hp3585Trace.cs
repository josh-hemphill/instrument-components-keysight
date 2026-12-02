using System.Collections.Frozen;
using System.Globalization;
using System.Text;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;
using InstrumentComponents.Scpi.Procedural;
namespace InstrumentComponents.Drivers.Keysight;
public sealed partial class Hp3585Factory
{
    private static readonly IReadOnlySet<Operation> Supported=ScalarSupported.Concat(new[]{Operation.CatalogSpectrumAnalyzerSetStartFrequency,Operation.CatalogSpectrumAnalyzerSetStopFrequency,Operation.CatalogSpectrumAnalyzerSetFrequencyRange,Operation.CatalogSpectrumAnalyzerSetInputImpedance,Operation.CatalogSpectrumAnalyzerSetVerticalScale,Operation.CatalogSpectrumAnalyzerSetInputRange,Operation.CatalogSpectrumAnalyzerSetTrackingOffset,Operation.CatalogSpectrumAnalyzerSetTrackingOffsetEnabled,Operation.CatalogSpectrumAnalyzerFetchTrace,Operation.CatalogSpectrumAnalyzerSingleSweep,Operation.CatalogSpectrumAnalyzerWaitOpc,Operation.CatalogSpectrumAnalyzerSweepContinuous,Operation.CatalogSpectrumAnalyzerClearTrace,Operation.CatalogSpectrumAnalyzerClearDisplay,Operation.CatalogSpectrumAnalyzerManualPoint,Operation.CatalogReset,Operation.CatalogDeviceClear}).ToFrozenSet();
    private static DriverException Bad()=>Error(DriverErrorKind.InvalidArgument,"Setting outside qualified 3585B contract");
    private static DriverException Malformed()=>Error(DriverErrorKind.Parse,"Invalid native 3585B complete record");
    private static DriverException Device()=>Error(DriverErrorKind.Device,"3585B state/status violates normal capture contract");
    private static string Hz(double value){if(!double.IsFinite(value)||value<0||value>40100000||value!=Math.Round(value*10)/10)throw Bad();return value.ToString("F1",CultureInfo.InvariantCulture);}
    private sealed record Metadata(double Start,double Stop,double Rbw,double Vbw,double Reference,double Division,double Range,double SweepSeconds);
    private static double DisplayDecimal(string text)
    {
        var t=text.Trim();var sign="";if(t.StartsWith('-')||t.StartsWith('+')){sign=t[..1];t=t[1..];}var parts=t.Split('.');if(parts.Length>2)throw Malformed();var groups=parts[0].Split(' ');
        if((groups[0].Length==0&&(groups.Length!=1||parts.Length!=2))||groups[0].Any(c=>!char.IsAsciiDigit(c))||groups.Skip(1).Any(g=>g.Length!=3||g.Any(c=>!char.IsAsciiDigit(c)))||parts.Length==2&&(parts[1].Length==0||parts[1].Any(c=>!char.IsAsciiDigit(c))))throw Malformed();
        return QualifiedScpiFactory.Decimal(sign+(string.Concat(groups).Length==0?"0":string.Concat(groups))+(parts.Length==2?"."+parts[1]:""));
    }
    private static double Labeled(string text,string prefix,string suffix){var t=text.Trim();if(!t.StartsWith(prefix,StringComparison.Ordinal)||!t.EndsWith(suffix,StringComparison.Ordinal)||t.Length<prefix.Length+suffix.Length)throw Malformed();return DisplayDecimal(t.Substring(prefix.Length,t.Length-prefix.Length-suffix.Length));}
    private static double Frequency(string text,string prefix){var t=text.Trim();if(!t.StartsWith(prefix,StringComparison.Ordinal))throw Malformed();t=t[prefix.Length..];if(t.EndsWith(" KHz",StringComparison.Ordinal))return DisplayDecimal(t[..^4])*1000;if(t.EndsWith(" Hz",StringComparison.Ordinal))return DisplayDecimal(t[..^3]);throw Malformed();}
    private static Metadata ParseMetadata(byte[] bytes)
    {
        if(bytes.Length!=173||bytes.Any(b=>b>127))throw Malformed();var widths=new[]{14,25,9,15,14,22,20,11,11,12};var lines=new string[10];var pos=0;
        for(var i=0;i<10;i++){var w=widths[i];if(bytes[pos+w]!=13||bytes[pos+w+1]!=10)throw Malformed();lines[i]=Encoding.ASCII.GetString(bytes,pos,w);if(lines[i].Any(char.IsControl))throw Malformed();pos+=w+2;}
        double start,stop;if(lines[5].StartsWith("START ",StringComparison.Ordinal)){start=Frequency(lines[5],"START ");stop=Frequency(lines[6],"STOP ");}else{var center=Frequency(lines[5],"CENTER ");var span=Frequency(lines[6],"SPAN ");start=center-span/2;stop=center+span/2;}
        var m=new Metadata(start,stop,Frequency(lines[7],"RBW "),Frequency(lines[8],"VBW "),Labeled(lines[0],"REF "," dBm"),Labeled(lines[2],""," dB/DIV"),Labeled(lines[3],"RANGE "," dBm"),0);
        var sweep=lines[9].Trim();if(!sweep.StartsWith("ST ",StringComparison.Ordinal))throw Malformed();var split=sweep.LastIndexOf(' ');if(split<=3)throw Malformed();var seconds=DisplayDecimal(sweep[3..split])*(sweep[(split+1)..] switch{"SEC"=>1,"MIN"=>60,"HR" or "HRS"=>3600,_=>throw Malformed()});
        m=m with {SweepSeconds=seconds};
        if(m.Start<0||m.Stop<m.Start||m.Stop>40100000||!new[]{1.0,2,5,10}.Contains(m.Division)||!new[]{3.0,10,30,100,300,1000,3000,10000,30000}.Contains(m.Rbw)||!new[]{1.0,3,10,30,100,300,1000,3000,10000,30000}.Contains(m.Vbw)||seconds<=0||m.Range< -40||m.Range>40||m.Reference<m.Range-100||m.Reference>m.Range+10)throw Device();return m;
    }
    private sealed partial class Core
    {
        private double? _input,_calibration,_trackingOffset;private bool _pending;private Metadata? _before,_captured;private double[]? _amplitudes;
        public MessageCapabilities Requirements(CatalogOperation operation){if(!extended)return new();var raw=operation is CatalogOperation.SpectrumAnalyzerSetStartFrequency or CatalogOperation.SpectrumAnalyzerSetStopFrequency or CatalogOperation.SpectrumAnalyzerSetFrequencyRange or CatalogOperation.SpectrumAnalyzerSetCenterFrequency or CatalogOperation.SpectrumAnalyzerSetSpan or CatalogOperation.SpectrumAnalyzerSetRbw or CatalogOperation.SpectrumAnalyzerSetVbw or CatalogOperation.SpectrumAnalyzerSetVerticalScale or CatalogOperation.SpectrumAnalyzerSetInputRange or CatalogOperation.SpectrumAnalyzerFetchTrace or CatalogOperation.SpectrumAnalyzerSingleSweep or CatalogOperation.SpectrumAnalyzerWaitOpc or CatalogOperation.SpectrumAnalyzerManualPoint or CatalogOperation.SpectrumAnalyzerSetRefLevel or CatalogOperation.SpectrumAnalyzerMarkerX or CatalogOperation.SpectrumAnalyzerMarkerY or CatalogOperation.SpectrumAnalyzerMarkerPeak;return new(operation==CatalogOperation.SpectrumAnalyzerFetchTrace?12013:operation==CatalogOperation.DeviceClear?0:256,EndOfMessage:raw,RawMessages:raw,StatusByte:true,AddressedClear:operation==CatalogOperation.DeviceClear,BoundedQueries:raw,ExclusiveSession:true);}
        public void Invalidate(){_input=_calibration=_trackingOffset=null;_pending=false;_before=_captured=null;_amplitudes=null;}
        public void Commit(CatalogRequest request)
        {
            switch(request){case SpectrumAnalyzerSetInputImpedanceRequest p:_input=p.Ohms;if(p.Ohms!=1000000)_calibration=p.Ohms;break;case SpectrumAnalyzerSetTrackingOffsetRequest p:_trackingOffset=p.Hz;_pending=false;break;case ResetRequest:_trackingOffset=null;_input=_calibration=50;_pending=false;break;case DeviceClearRequest:Invalidate();break;case SpectrumAnalyzerSingleSweepRequest:_pending=true;break;default:_pending=false;break;}
        }
        private static MessageStep Raw(string command,int max,Func<byte[],CatalogReply?> decode)=>new(command,MaxBytes:max,EndOfMessage:true,DecodeBytes:decode);
        private static MessageStep Status()=>new("",DecodeBytes:b=>{if(b.Length!=1)throw Malformed();if((b[0]&1)!=0)throw Device();return null;},Action:MessageAction.ReadStatus,Duration:TimeSpan.FromSeconds(5));
        private static MessageStep CaptureStatus()=>Raw("D6,T4",2,b=>{if(b.Length!=2)throw Malformed();if((b[0]&0xdd)!=0||((b[0]&0x20)!=0?!new byte[]{8,13,22,29,30,32,33}.Contains(b[1]):!new byte[]{0,8,13,22,29,30,32,33}.Contains(b[1])))throw Device();return null;});
        private MessageStep Poll()=>new("",Action:MessageAction.PollStatus,Duration:sweepTimeout,ReadyMask:8,ErrorMask:1);
        private List<MessageStep> Start()
        {
            var s=new List<MessageStep>{Status()};s.AddRange(new[]{"DG","AB0","MH0","TA1","TB0","TP0","OF0","NL0","CN0","CL","AR0"}.Select(c=>new MessageStep(c)));
            s.Add(Raw("D7,T4",173,b=>{_before=ParseMetadata(b);_captured=null;_amplitudes=null;return null;}));s.AddRange(new[]{"S2","CQ","S2"}.Select(c=>new MessageStep(c)));return s;
        }
        private IReadOnlyList<MessageStep>? PrepareTrace(CatalogRequest request)
        {
            if(!extended)return null;if(_pending&&request is not(SpectrumAnalyzerWaitOpcRequest or DeviceClearRequest or ResetRequest))throw Bad();var commands=new List<string>();
            switch(request){
                case SpectrumAnalyzerSetRefLevelRequest p:if(!double.IsFinite(p.Dbm)||p.Dbm< -140||p.Dbm>50||p.Dbm!=Math.Round(p.Dbm*10)/10)throw Bad();return[Status(),Raw("D7,T4",173,b=>{var m=ParseMetadata(b);if(p.Dbm<m.Range-100||p.Dbm>m.Range+10)throw Bad();return null;}),new("RL"+p.Dbm.ToString("F1",CultureInfo.InvariantCulture)+"DM"),Status(),Raw("D7,T4",173,b=>ParseMetadata(b).Reference==p.Dbm?null:throw Device())];
                case SpectrumAnalyzerMarkerXRequest or SpectrumAnalyzerMarkerYRequest or SpectrumAnalyzerMarkerPeakRequest:
                    List<MessageStep> marker=[Status(),new("DG"),new("OF0"),new("NL0"),new("CN0"),new("CL"),Raw("D7,T4",173,b=>{ParseMetadata(b);return null;})];marker.Add(request is SpectrumAnalyzerMarkerPeakRequest?new("SP"):new("D2,T6",b=>Decode(b,request is SpectrumAnalyzerMarkerXRequest?Unit.Hertz:Unit.Dbm)));marker.Add(Status());return marker;
                case SpectrumAnalyzerSetCenterFrequencyRequest p:commands.Add("CF"+IntegerHz(p.Hz).ToString(CultureInfo.InvariantCulture)+"HZ");break;
                case SpectrumAnalyzerSetSpanRequest p:commands.Add("FS"+IntegerHz(p.Hz).ToString(CultureInfo.InvariantCulture)+"HZ");break;
                case SpectrumAnalyzerSetRbwRequest p:commands.Add(Bandwidth(p.Hz,false));break;
                case SpectrumAnalyzerSetVbwRequest p:commands.Add(Bandwidth(p.Hz,true));break;
                case SpectrumAnalyzerSetStartFrequencyRequest p:commands.Add("FA"+Hz(p.Hz)+"HZ");break;
                case SpectrumAnalyzerSetStopFrequencyRequest p:commands.Add("FB"+Hz(p.Hz)+"HZ");break;
                case SpectrumAnalyzerSetFrequencyRangeRequest p:var a=Hz(p.StartHz);var b=Hz(p.StopHz);if(p.StopHz<p.StartHz)throw Bad();commands.AddRange(["FA"+a+"HZ","FB"+b+"HZ"]);break;
                case SpectrumAnalyzerSetInputImpedanceRequest p:commands.Add(p.Ohms switch{50=>"I2",75=>"I3",1000000 when _calibration is not null=>"I1",_=>throw Bad()});break;
                case SpectrumAnalyzerSetVerticalScaleRequest p:if(!new[]{1.0,2,5,10}.Contains(p.DbPerDivision))throw Bad();commands.Add("DD"+p.DbPerDivision.ToString("F0",CultureInfo.InvariantCulture)+"DB");break;
                case SpectrumAnalyzerSetInputRangeRequest p:if(p.Range is <1 or >12)throw Bad();if(_calibration is null)throw Bad();commands.Add("R"+p.Range.ToString("D2",CultureInfo.InvariantCulture));break;
                case SpectrumAnalyzerSetTrackingOffsetRequest p:if(p.Hz<0||p.Hz>1500||p.Hz!=Math.Round(p.Hz*10)/10)throw Bad();commands.AddRange(["TO1","CS"+p.Hz.ToString("F1",CultureInfo.InvariantCulture)+"HZ","AC1"]);break;
                case SpectrumAnalyzerSetTrackingOffsetEnabledRequest{Enabled:false}:commands.AddRange(["TO0","AC1"]);break;
                case SpectrumAnalyzerSetTrackingOffsetEnabledRequest:var offset=_trackingOffset??throw Bad();commands.AddRange(["TO1","CS"+offset.ToString("F1",CultureInfo.InvariantCulture)+"HZ","AC1"]);break;
                case SpectrumAnalyzerClearTraceRequest:commands.Add("CA");break;case SpectrumAnalyzerClearDisplayRequest:commands.Add("CL");break;
                case SpectrumAnalyzerSweepContinuousRequest p:commands.Add(p.Enabled?"S1":"S2");break;
                case ResetRequest:return[new("PO0"),Status()];case DeviceClearRequest:return[new("",Action:MessageAction.DeviceClear),Status()];
                case SpectrumAnalyzerSingleSweepRequest:return Start();
                case SpectrumAnalyzerWaitOpcRequest:if(!_pending)throw Bad();return[Poll(),new("CC"),CaptureStatus()];
                case SpectrumAnalyzerFetchTraceRequest:
                    if(_input is null||_calibration is null)throw Bad();var s=Start();s.AddRange([Poll(),new("CC"),CaptureStatus(),Raw("D7,T4",173,bytes=>{var m=ParseMetadata(bytes);if(m!=_before||m.Stop<=m.Start)throw Device();_captured=m;return null;}),Raw("D3,T4",12013,Trace),Raw("D7,T4",173,Finish),CaptureStatus()]);return s;
                case SpectrumAnalyzerManualPointRequest p:var v=Hz(p.Hz);return[Status(),Raw("D7,T4",173,bytes=>{var m=ParseMetadata(bytes);if(p.Hz<m.Start||p.Hz>m.Stop)throw Bad();return null;}),new("CQ"),new("S3"+v+"HZ"),Poll(),new("CC"),CaptureStatus()];
                default:return null;
            }
            var steps=new List<MessageStep>{Status()};steps.AddRange(commands.Select(c=>new MessageStep(c)));steps.Add(Status());
            bool? Match(Metadata m)=>request switch{
                SpectrumAnalyzerSetStartFrequencyRequest p=>m.Start==p.Hz,
                SpectrumAnalyzerSetStopFrequencyRequest p=>m.Stop==p.Hz,
                SpectrumAnalyzerSetFrequencyRangeRequest p=>m.Start==p.StartHz&&m.Stop==p.StopHz,
                SpectrumAnalyzerSetCenterFrequencyRequest p=>(m.Start+m.Stop)/2==p.Hz,
                SpectrumAnalyzerSetSpanRequest p=>m.Stop-m.Start==p.Hz,
                SpectrumAnalyzerSetRbwRequest p=>m.Rbw==p.Hz,SpectrumAnalyzerSetVbwRequest p=>m.Vbw==p.Hz,
                SpectrumAnalyzerSetVerticalScaleRequest p=>m.Division==p.DbPerDivision,
                SpectrumAnalyzerSetInputRangeRequest p=>m.Range==(-30+5*p.Range-(_input==1000000&&_calibration==75?1.8:0)),_=>null};
            if(request is SpectrumAnalyzerSetStartFrequencyRequest or SpectrumAnalyzerSetStopFrequencyRequest or SpectrumAnalyzerSetFrequencyRangeRequest or SpectrumAnalyzerSetCenterFrequencyRequest or SpectrumAnalyzerSetSpanRequest or SpectrumAnalyzerSetRbwRequest or SpectrumAnalyzerSetVbwRequest or SpectrumAnalyzerSetVerticalScaleRequest or SpectrumAnalyzerSetInputRangeRequest)steps.Add(Raw("D7,T4",173,b=>Match(ParseMetadata(b))==true?null:throw Device()));
            return steps;
        }
        private CatalogReply? Trace(byte[] bytes)
        {
            if(bytes.Length!=12013||bytes.Any(b=>b>127)||bytes[^2]!=13||bytes[^1]!=10)throw Malformed();var fields=Encoding.ASCII.GetString(bytes,0,12011).Split(',');if(fields.Length!=1001)throw Malformed();var values=new double[1001];
            for(var i=0;i<fields.Length;i++){var f=fields[i];if(f.Length!=11||!f.EndsWith("E-0",StringComparison.Ordinal))throw Malformed();var fixedField=f[..8];if(fixedField[1..5].All(c=>c==' '))fixedField=fixedField[..1]+"   0"+fixedField[5..];values[i]=Field(fixedField,4,2);}_amplitudes=values;return null;
        }
        private CatalogReply Finish(byte[] bytes)
        {
            var m=ParseMetadata(bytes);if(m!=_captured||_amplitudes?.Length!=1001)throw Device();var step=(m.Stop-m.Start)/1000;var frequency=Enumerable.Range(0,1001).Select(i=>m.Start+i*step).ToArray();frequency[^1]=m.Stop;
            return new CatalogReply.Spectrum(new(frequency,_amplitudes,m.Start,m.Stop,m.Rbw,m.Vbw,true,m.Reference,m.Division,SpectrumRepresentation.PeakBins,step,_input,_calibration));
        }
    }
}
