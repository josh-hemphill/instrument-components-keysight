using System.Collections.Frozen;
using System.Globalization;
using System.Text;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;
using InstrumentComponents.Scpi.Procedural;
namespace InstrumentComponents.Drivers.Keysight;
public sealed partial class Hp3585Factory
{
    private static readonly IReadOnlySet<Operation> Supported=ScalarSupported.Concat(new[]{Operation.CatalogSpectrumAnalyzerSetStartFrequency,Operation.CatalogSpectrumAnalyzerSetSweepTime,Operation.CatalogSpectrumAnalyzerSetReferenceLevel,Operation.CatalogSpectrumAnalyzerFetchSpectrum,Operation.CatalogSpectrumAnalyzerSetStopFrequency,Operation.CatalogSpectrumAnalyzerSetFrequencyRange,Operation.CatalogSpectrumAnalyzerSetInputImpedance,Operation.CatalogSpectrumAnalyzerSetVerticalScale,Operation.CatalogSpectrumAnalyzerSetInputRange,Operation.CatalogSpectrumAnalyzerSetTrackingOffset,Operation.CatalogSpectrumAnalyzerSetTrackingOffsetEnabled,Operation.CatalogSpectrumAnalyzerFetchTrace,Operation.CatalogSpectrumAnalyzerSingleSweep,Operation.CatalogSpectrumAnalyzerWaitOpc,Operation.CatalogSpectrumAnalyzerSweepContinuous,Operation.CatalogSpectrumAnalyzerClearTrace,Operation.CatalogSpectrumAnalyzerClearDisplay,Operation.CatalogSpectrumAnalyzerManualPoint,Operation.CatalogReset,Operation.CatalogDeviceClear}).ToFrozenSet();
    private static DriverException Bad()=>Error(DriverErrorKind.InvalidArgument,"Setting outside qualified 3585B contract");
    private static DriverException Malformed()=>Error(DriverErrorKind.Parse,"Invalid native 3585B complete record");
    private static DriverException Device()=>Error(DriverErrorKind.Device,"3585B state/status violates normal capture contract");
    private static string Hz(double value){if(!double.IsFinite(value)||value<0||value>40100000||value!=Math.Round(value*10)/10)throw Bad();return value.ToString("F1",CultureInfo.InvariantCulture);}
    private sealed record Metadata(double Start,double Stop,double Rbw,double Vbw,double Reference,double Division,double Range,double SweepSeconds,SpectrumAmplitudeUnit Unit,
        long SpanTicks,long StartHalfTicks,long StopHalfTicks,long ReferenceTicks,long RangeTicks,long SweepTicks,long SweepResolutionTicks);
    private static double DisplayDecimal(string text)
    {
        var t=text.Trim();var sign="";if(t.StartsWith('-')||t.StartsWith('+')){sign=t[..1];t=t[1..];}var parts=t.Split('.');if(parts.Length>2)throw Malformed();var groups=parts[0].Split(' ');
        if((groups[0].Length==0&&(groups.Length!=1||parts.Length!=2))||groups[0].Any(c=>!char.IsAsciiDigit(c))||groups.Skip(1).Any(g=>g.Length!=3||g.Any(c=>!char.IsAsciiDigit(c)))||parts.Length==2&&(parts[1].Length==0||parts[1].Any(c=>!char.IsAsciiDigit(c))))throw Malformed();
        return QualifiedScpiFactory.Decimal(sign+(string.Concat(groups).Length==0?"0":string.Concat(groups))+(parts.Length==2?"."+parts[1]:""));
    }
    private static double Labeled(string text,string prefix,string suffix){var t=text.Trim();if(!t.StartsWith(prefix,StringComparison.Ordinal)||!t.EndsWith(suffix,StringComparison.Ordinal)||t.Length<prefix.Length+suffix.Length)throw Malformed();return DisplayDecimal(t.Substring(prefix.Length,t.Length-prefix.Length-suffix.Length));}
    private static long DisplayTicks(string text,int places)
    {
        DisplayDecimal(text); // Validate grouping/sign grammar; do not use its binary value.
        var value=text.Trim();var negative=value.StartsWith('-');
        if(value.StartsWith('-')||value.StartsWith('+'))value=value[1..];
        var parts=value.Split('.');var whole=parts[0].Replace(" ","");var fraction=parts.Length==2?parts[1]:"";
        if(fraction.Length>places&&fraction[places..].Any(c=>c!='0'))throw Malformed();
        fraction=fraction[..Math.Min(fraction.Length,places)].PadRight(places,'0');
        if(!long.TryParse(whole.Length==0?"0":whole,NumberStyles.None,CultureInfo.InvariantCulture,out var integer)
            ||!long.TryParse(fraction,NumberStyles.None,CultureInfo.InvariantCulture,out var fractional))throw Malformed();
        var scale=places switch{1=>10L,2=>100L,4=>10000L,_=>throw Malformed()};
        if(integer>(long.MaxValue-fractional)/scale)throw Malformed();
        var ticks=integer*scale+fractional;return negative?-ticks:ticks;
    }
    private static long FrequencyTicks(string text,string prefix)
    {
        var value=text.Trim();if(!value.StartsWith(prefix,StringComparison.Ordinal))throw Malformed();value=value[prefix.Length..];
        if(value.EndsWith(" KHz",StringComparison.Ordinal))return DisplayTicks(value[..^4],4);
        if(value.EndsWith(" Hz",StringComparison.Ordinal))return DisplayTicks(value[..^3],1);
        throw Malformed();
    }
    private static double Frequency(string text,string prefix)=>FrequencyTicks(text,prefix)/10.0;
    private static (long Ticks,SpectrumAmplitudeUnit Unit) LevelTicks(string text,string prefix)
    {
        var value=text.Trim();if(!value.StartsWith(prefix,StringComparison.Ordinal))throw Malformed();
        foreach(var (suffix,unit) in new[]{(" dBm",SpectrumAmplitudeUnit.Dbm),(" dBV",SpectrumAmplitudeUnit.Dbv),(" dBv",SpectrumAmplitudeUnit.Dbv)})
            if(value.EndsWith(suffix,StringComparison.Ordinal)){if(value.Length<prefix.Length+suffix.Length)throw Malformed();return(DisplayTicks(value.Substring(prefix.Length,value.Length-prefix.Length-suffix.Length),1),unit);}
        throw Malformed();
    }
    private static (double Level,SpectrumAmplitudeUnit Unit) LogLevel(string text,string prefix)
    {
        foreach(var (suffix,unit) in new[]{(" dBm",SpectrumAmplitudeUnit.Dbm),(" dBV",SpectrumAmplitudeUnit.Dbv),(" dBv",SpectrumAmplitudeUnit.Dbv)})
            if(text.Trim().EndsWith(suffix,StringComparison.Ordinal))return(Labeled(text,prefix,suffix),unit);
        throw Malformed();
    }
    private static string ReferenceText(double value)
    {
        if(!double.IsFinite(value)||value< -160||value>60||value!=Math.Round(value*10)/10)throw Bad();
        var text=value.ToString(value==Math.Truncate(value)?"F0":"F1",CultureInfo.InvariantCulture);
        if(text.Count(char.IsAsciiDigit)>3)throw Bad();
        return text;
    }
    private static string SweepText(double seconds)
    {
        if(!double.IsFinite(seconds)||seconds<0.2||seconds>999999)throw Bad();
        var ticks=(long)Math.Round(seconds*10);
        if(seconds!=ticks/10.0||(seconds<100000?ticks%2!=0:ticks%10!=0))throw Bad();
        return ticks%10==0?(ticks/10).ToString(CultureInfo.InvariantCulture):(ticks/10).ToString(CultureInfo.InvariantCulture)+"."+(ticks%10).ToString(CultureInfo.InvariantCulture);
    }
    private static void SettingStatus(byte[] bytes,bool allowUncal)
    {
        if(bytes.Length!=2)throw Malformed();
        // Sweep/down-range are permitted during configuration; severe conditions are not.
        if((bytes[0]&(allowUncal?0x55:0x5d))!=0||!new byte[]{0,8,13,22,29,30,32,33}.Contains(bytes[1])||((bytes[0]&32)!=0&&bytes[1]==0))throw Device();
    }
    private static double DisplayResolution(double seconds)=>seconds<100?.2:seconds<1000?1:seconds<6000?6:seconds<360000?360:3600;
    private static Metadata ParseMetadata(byte[] bytes)
    {
        if(bytes.Length!=173||bytes.Any(b=>b>127))throw Malformed();
        var widths=new[]{14,25,9,15,14,22,20,11,11,12};var lines=new string[10];var pos=0;
        for(var i=0;i<10;i++){
            var width=widths[i];if(bytes[pos+width]!=13||bytes[pos+width+1]!=10)throw Malformed();
            lines[i]=Encoding.ASCII.GetString(bytes,pos,width);if(lines[i].Any(char.IsControl))throw Malformed();pos+=width+2;
        }
        double start,stop;long spanTicks,startHalfTicks,stopHalfTicks;
        if(lines[5].StartsWith("START ",StringComparison.Ordinal)){
            var first=FrequencyTicks(lines[5],"START ");var last=FrequencyTicks(lines[6],"STOP ");
            if(first is <0 or >401000000||last is <0 or >401000000)throw Device();
            start=first/10.0;stop=last/10.0;spanTicks=last-first;startHalfTicks=2*first;stopHalfTicks=2*last;
        }else{
            var center=FrequencyTicks(lines[5],"CENTER ");spanTicks=FrequencyTicks(lines[6],"SPAN ");
            if(center is <0 or >401000000||spanTicks is <0 or >401000000)throw Device();
            startHalfTicks=2*center-spanTicks;stopHalfTicks=2*center+spanTicks;start=startHalfTicks/20.0;stop=stopHalfTicks/20.0;
        }
        if(start<0||stop<start||stop>40100000)throw Device();
        var reference=LevelTicks(lines[0],"REF ");var range=LevelTicks(lines[3],"RANGE ");
        if(reference.Unit!=range.Unit)throw Malformed();
        var sweep=lines[9].Trim();if(!sweep.StartsWith("ST ",StringComparison.Ordinal))throw Malformed();
        var split=sweep.LastIndexOf(' ');if(split<=3)throw Malformed();
        var nativeTicks=DisplayTicks(sweep[3..split],1);var unit=sweep[(split+1)..];
        var multiplier=unit switch{"SEC"=>1L,"MIN"=>60L,"HR" or "HRS"=>3600L,_=>throw Malformed()};
        if(nativeTicks>long.MaxValue/multiplier||nativeTicks<long.MinValue/multiplier)throw Malformed();
        var ticks=nativeTicks*multiplier;
        var gridOk=unit switch{
            "SEC"=>ticks is >=2 and <=10000&&(ticks<1000?ticks%2==0:ticks%10==0),
            "MIN"=>ticks is >=9960 and <=60000,
            "HR" or "HRS"=>ticks is >=57600 and <=2147481600&&(ticks<3600000||nativeTicks%10==0),
            _=>false};
        if(!gridOk)throw Malformed();
        var resolution=unit switch{"SEC"=>ticks<1000?2:10,"MIN"=>60,_=>ticks<3600000?3600:36000};
        var m=new Metadata(start,stop,Frequency(lines[7],"RBW "),Frequency(lines[8],"VBW "),reference.Ticks/10.0,Labeled(lines[2],""," dB/DIV"),range.Ticks/10.0,ticks/10.0,reference.Unit,spanTicks,startHalfTicks,stopHalfTicks,reference.Ticks,range.Ticks,ticks,resolution);
        if(!new[]{1.0,2,5,10}.Contains(m.Division)||!new[]{3.0,10,30,100,300,1000,3000,10000,30000}.Contains(m.Rbw)
            ||!new[]{1.0,3,10,30,100,300,1000,3000,10000,30000}.Contains(m.Vbw)||m.Range< -40||m.Range>40
            ||m.ReferenceTicks<m.RangeTicks-1000||m.ReferenceTicks>m.RangeTicks+100)throw Device();
        return m;
    }
    private sealed partial class Core
    {
        private double? _input,_calibration,_trackingOffset;private bool _pending,_legacyCapture;private Metadata? _before,_captured;private double[]? _amplitudes;
        public MessageCapabilities Requirements(CatalogOperation operation){if(!extended)return new();var raw=operation is CatalogOperation.SpectrumAnalyzerSetSweepTime or CatalogOperation.SpectrumAnalyzerSetReferenceLevel or CatalogOperation.SpectrumAnalyzerFetchSpectrum or CatalogOperation.SpectrumAnalyzerSetStartFrequency or CatalogOperation.SpectrumAnalyzerSetStopFrequency or CatalogOperation.SpectrumAnalyzerSetFrequencyRange or CatalogOperation.SpectrumAnalyzerSetCenterFrequency or CatalogOperation.SpectrumAnalyzerSetSpan or CatalogOperation.SpectrumAnalyzerSetRbw or CatalogOperation.SpectrumAnalyzerSetVbw or CatalogOperation.SpectrumAnalyzerSetVerticalScale or CatalogOperation.SpectrumAnalyzerSetInputRange or CatalogOperation.SpectrumAnalyzerFetchTrace or CatalogOperation.SpectrumAnalyzerSingleSweep or CatalogOperation.SpectrumAnalyzerWaitOpc or CatalogOperation.SpectrumAnalyzerManualPoint or CatalogOperation.SpectrumAnalyzerSetRefLevel or CatalogOperation.SpectrumAnalyzerMarkerX or CatalogOperation.SpectrumAnalyzerMarkerY or CatalogOperation.SpectrumAnalyzerMarkerPeak;return new(operation is CatalogOperation.SpectrumAnalyzerFetchTrace or CatalogOperation.SpectrumAnalyzerFetchSpectrum?12013:operation==CatalogOperation.DeviceClear?0:256,EndOfMessage:raw,RawMessages:raw,StatusByte:true,AddressedClear:operation==CatalogOperation.DeviceClear,BoundedQueries:raw,ExclusiveSession:true);}
        public void Invalidate(){_input=_calibration=_trackingOffset=null;_pending=false;_before=_captured=null;_amplitudes=null;}
        public void Commit(CatalogRequest request)
        {
            switch(request){case SpectrumAnalyzerSetInputImpedanceRequest p:_input=p.Ohms;if(p.Ohms!=1000000)_calibration=p.Ohms;break;case SpectrumAnalyzerSetTrackingOffsetRequest p:_trackingOffset=p.Hz;_pending=false;break;case ResetRequest:_trackingOffset=null;_input=_calibration=50;_pending=false;break;case DeviceClearRequest:Invalidate();break;case SpectrumAnalyzerSingleSweepRequest:_pending=true;break;default:_pending=false;break;}
        }
        private static MessageStep Raw(string command,int max,Func<byte[],CatalogReply?> decode)=>new(command,MaxBytes:max,EndOfMessage:true,DecodeBytes:decode);
        private static MessageStep Status()=>new("",DecodeBytes:b=>{if(b.Length!=1)throw Malformed();if((b[0]&1)!=0)throw Device();return null;},Action:MessageAction.ReadStatus,Duration:TimeSpan.FromSeconds(5));
        private static MessageStep CaptureStatus()=>Raw("D6,T4",2,b=>{if(b.Length!=2)throw Malformed();if((b[0]&0xdd)!=0||((b[0]&0x20)!=0?!new byte[]{8,13,22,29,30,32,33}.Contains(b[1]):!new byte[]{0,8,13,22,29,30,32,33}.Contains(b[1])))throw Device();return null;});
        private MessageStep Poll()=>new("",Action:MessageAction.PollStatus,Duration:sweepTimeout,ReadyMask:8,ErrorMask:1);
        private List<MessageStep> Start(bool legacy)
        {
            var s=new List<MessageStep>{Status()};if(legacy)s.Add(Raw("D7,T4",173,b=>ParseMetadata(b).Unit==SpectrumAmplitudeUnit.Dbm?null:throw Bad()));s.AddRange(new[]{"DG","AB0","MH0","TA1","TB0","TP0","OF0","NL0","CN0","CL","AR0"}.Select(c=>new MessageStep(c)));
            s.Add(Raw("D7,T4",173,b=>{_before=ParseMetadata(b);_legacyCapture=legacy;if(legacy&&_before.Unit!=SpectrumAmplitudeUnit.Dbm)throw Bad();_captured=null;_amplitudes=null;return null;}));s.AddRange(new[]{"S2","CQ","S2"}.Select(c=>new MessageStep(c)));return s;
        }
        private IReadOnlyList<MessageStep> ReferencePlan(double value,SpectrumAmplitudeUnit unit)
        {
            var text=ReferenceText(value);if(!Enum.IsDefined(unit))throw Bad();var suffix=unit==SpectrumAmplitudeUnit.Dbm?"DM":"DV";
            return[Status(),Raw("D6,T4",2,b=>{SettingStatus(b,true);return null;}),Raw("D7,T4",173,b=>{var m=ParseMetadata(b);if(m.Unit==unit&&((long)Math.Round(value*10)<m.RangeTicks-1000||(long)Math.Round(value*10)>m.RangeTicks+100))throw Bad();return null;}),new("RL"+text+suffix),Status(),Raw("D6,T4",2,b=>{SettingStatus(b,true);return null;}),Raw("D7,T4",173,b=>{var m=ParseMetadata(b);if(m.Unit!=unit||m.Reference!=value)throw Device();return null;})];
        }
        private IReadOnlyList<MessageStep>? PrepareTrace(CatalogRequest request)
        {
            if(!extended)return null;if(_pending&&request is not(SpectrumAnalyzerWaitOpcRequest or DeviceClearRequest or ResetRequest))throw Bad();var commands=new List<string>();
            switch(request){
                case SpectrumAnalyzerSetRefLevelRequest p:if(p.Dbm< -140||p.Dbm>50)throw Bad();return ReferencePlan(p.Dbm,SpectrumAmplitudeUnit.Dbm);
                case SpectrumAnalyzerSetReferenceLevelRequest p:return ReferencePlan(p.Level,p.AmplitudeUnit);
                case SpectrumAnalyzerSetSweepTimeRequest p:
                    var duration=SweepText(p.Seconds);
                    return[Status(),Raw("D6,T4",2,b=>{SettingStatus(b,true);return null;}),Raw("D7,T4",173,b=>{var m=ParseMetadata(b);var span=m.SpanTicks;var factor=m.Rbw>=10000?10:200;if(span<=0||(long)Math.Round(p.Seconds*10)>span*factor)throw Bad();return null;}),new("ST"+duration+"SC"),Status(),Raw("D6,T4",2,b=>{SettingStatus(b,false);return null;}),Raw("D7,T4",173,b=>{var actual=ParseMetadata(b);var target=(long)Math.Round(p.Seconds*10);var resolution=Math.Max(actual.SweepResolutionTicks,(long)(DisplayResolution(p.Seconds)*10));if(target<1000||actual.SweepTicks<1000?actual.SweepTicks!=target:Math.Abs(actual.SweepTicks-target)>=resolution)throw Device();return null;})];
                case SpectrumAnalyzerMarkerXRequest or SpectrumAnalyzerMarkerYRequest or SpectrumAnalyzerMarkerPeakRequest:
                    List<MessageStep> marker=[Status()];if(request is SpectrumAnalyzerMarkerYRequest)marker.Add(Raw("D7,T4",173,b=>ParseMetadata(b).Unit==SpectrumAmplitudeUnit.Dbm?null:throw Bad()));marker.AddRange([new("DG"),new("OF0"),new("NL0"),new("CN0"),new("CL"),Raw("D7,T4",173,b=>{if(request is SpectrumAnalyzerMarkerYRequest){if(ParseMetadata(b).Unit!=SpectrumAmplitudeUnit.Dbm)throw Bad();try{if(LogLevel(Encoding.ASCII.GetString(b,71,14),"").Unit!=SpectrumAmplitudeUnit.Dbm)throw Bad();}catch(DriverException){throw Bad();}}else ParseMetadata(b);return null;})]);marker.Add(request is SpectrumAnalyzerMarkerPeakRequest?new("SP"):new("D2,T6",b=>Decode(b,request is SpectrumAnalyzerMarkerXRequest?Unit.Hertz:Unit.Dbm)));marker.Add(Status());return marker;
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
                case SpectrumAnalyzerSingleSweepRequest:return Start(false);
                case SpectrumAnalyzerWaitOpcRequest:if(!_pending)throw Bad();return[Poll(),new("CC"),CaptureStatus()];
                case SpectrumAnalyzerFetchTraceRequest or SpectrumAnalyzerFetchSpectrumRequest:
                    if(_input is null||_calibration is null)throw Bad();var s=Start(request is SpectrumAnalyzerFetchTraceRequest);s.AddRange([Poll(),new("CC"),CaptureStatus(),Raw("D7,T4",173,bytes=>{var m=ParseMetadata(bytes);if(m!=_before||m.Stop<=m.Start)throw Device();_captured=m;return null;}),Raw("D3,T4",12013,Trace),Raw("D7,T4",173,Finish),CaptureStatus()]);return s;
                case SpectrumAnalyzerManualPointRequest p:var v=Hz(p.Hz);return[Status(),Raw("D7,T4",173,bytes=>{var m=ParseMetadata(bytes);if(p.Hz<m.Start||p.Hz>m.Stop)throw Bad();return null;}),new("CQ"),new("S3"+v+"HZ"),Poll(),new("CC"),CaptureStatus()];
                default:return null;
            }
            var steps=new List<MessageStep>{Status()};steps.AddRange(commands.Select(c=>new MessageStep(c)));steps.Add(Status());
            bool? Match(Metadata m)=>request switch{
                SpectrumAnalyzerSetStartFrequencyRequest p=>m.StartHalfTicks==(long)Math.Round(p.Hz*20),
                SpectrumAnalyzerSetStopFrequencyRequest p=>m.StopHalfTicks==(long)Math.Round(p.Hz*20),
                SpectrumAnalyzerSetFrequencyRangeRequest p=>m.StartHalfTicks==(long)Math.Round(p.StartHz*20)&&m.StopHalfTicks==(long)Math.Round(p.StopHz*20),
                SpectrumAnalyzerSetCenterFrequencyRequest p=>m.StartHalfTicks+m.StopHalfTicks==(long)Math.Round(p.Hz*40),
                SpectrumAnalyzerSetSpanRequest p=>m.SpanTicks==(long)Math.Round(p.Hz*10),
                SpectrumAnalyzerSetRbwRequest p=>m.Rbw==p.Hz,SpectrumAnalyzerSetVbwRequest p=>m.Vbw==p.Hz,
                SpectrumAnalyzerSetVerticalScaleRequest p=>m.Division==p.DbPerDivision,
                SpectrumAnalyzerSetInputRangeRequest p=>RangeMatches(m,p.Range),_=>null};
            if(request is SpectrumAnalyzerSetStartFrequencyRequest or SpectrumAnalyzerSetStopFrequencyRequest or SpectrumAnalyzerSetFrequencyRangeRequest or SpectrumAnalyzerSetCenterFrequencyRequest or SpectrumAnalyzerSetSpanRequest or SpectrumAnalyzerSetRbwRequest or SpectrumAnalyzerSetVbwRequest or SpectrumAnalyzerSetVerticalScaleRequest or SpectrumAnalyzerSetInputRangeRequest)steps.Add(Raw("D7,T4",173,b=>Match(ParseMetadata(b))==true?null:throw Device()));
            return steps;
        }
        private bool RangeMatches(Metadata m,uint range)
        {
            var nominal=(-30+5*(long)range)*10;
            if(m.Unit==SpectrumAmplitudeUnit.Dbm)return m.RangeTicks==nominal-(_input==1000000&&_calibration==75?18:0);
            if(_input==75){var lower=(long)Math.Floor((nominal*10-1125)/10.0);return m.RangeTicks==lower||m.RangeTicks==lower+1;}
            return m.RangeTicks==nominal-130;
        }
        private CatalogReply? Trace(byte[] bytes)
        {
            if(bytes.Length!=12013||bytes.Any(b=>b>127)||bytes[^2]!=13||bytes[^1]!=10)throw Malformed();var fields=Encoding.ASCII.GetString(bytes,0,12011).Split(',');if(fields.Length!=1001)throw Malformed();var values=new double[1001];
            for(var i=0;i<fields.Length;i++){var f=fields[i];if(f.Length!=11||!f.EndsWith("E-0",StringComparison.Ordinal))throw Malformed();var fixedField=f[..8];if(fixedField[1..5].All(c=>c==' '))fixedField=fixedField[..1]+"   0"+fixedField[5..];values[i]=Field(fixedField,4,2);}_amplitudes=values;return null;
        }
        private CatalogReply Finish(byte[] bytes)
        {
            var m=ParseMetadata(bytes);if(m!=_captured||_amplitudes?.Length!=1001)throw Device();var step=(m.Stop-m.Start)/1000;var frequency=Enumerable.Range(0,1001).Select(i=>m.Start+i*step).ToArray();frequency[^1]=m.Stop;
            if(!_legacyCapture)return new CatalogReply.Capture(new(frequency,_amplitudes,m.Start,m.Stop,m.Rbw,m.Vbw,true,m.Reference,m.Division,m.Unit,SpectrumRepresentation.PeakBins,step,_input,m.Unit==SpectrumAmplitudeUnit.Dbm?_calibration:null,m.SweepSeconds));
            return new CatalogReply.Spectrum(new(frequency,_amplitudes,m.Start,m.Stop,m.Rbw,m.Vbw,true,m.Reference,m.Division,SpectrumRepresentation.PeakBins,step,_input,_calibration));
        }
    }
}
