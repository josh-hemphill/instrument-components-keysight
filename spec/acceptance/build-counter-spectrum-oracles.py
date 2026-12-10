"""Manual-derived gap oracles; no driver implementation is imported.

53131-90044 2-38/39,4-57/59,4-95/97. 03585-90017 3-4-7/8,
3-5-18/21,3-7-5,3-9-11/16. Synthetic protocol evidence, never bench evidence.
"""
from pathlib import Path
import copy
import json
ROOT=Path(__file__).resolve().parents[2]
CASES=[]
def call(op,**args):return dict(operation=op,arguments=args)
def w(m):return dict(kind='write',message=m)
def q(m,r):return dict(kind='query',message=m,response=r)
def raw(m,r,max_bytes=173):return dict(kind='raw',message=m,response=r,maxBytes=max_bytes)
def status(n=0):return dict(kind='status',value=n)
def d6(n=0,e=0):return dict(kind='raw',message='D6,T4',bytes=[n,e],maxBytes=2)
CLOSE=dict(kind='close')
def case(device,id,calls,script,expected=None,error=None):
 c=dict(id='keysight.'+device+'|G|'+id,calls=calls,script=script+[CLOSE])
 if error:c['expectedError']=error
 else:c['expected']=expected or dict(kind='unit')
 CASES.append(c);return c

def meta(unit='dBm',ref='-10.0',rng='30.0',sweep='1.0 SEC',start='950 000.0',stop='1 050 000.0',rbw='1 KHz',vbw='300 Hz'):
 widths=[14,25,9,15,14,22,20,11,11,12]
 lines=[f'REF {ref} {unit}','MARKER 1 000 000.0 Hz','5 dB/DIV',f'RANGE {rng} {unit}',f'-42.75 {unit}',f'START {start} Hz',f'STOP {stop} Hz',f'RBW {rbw}',f'VBW {vbw}',f'ST {sweep}']
 assert all(len(x)<=width for x,width in zip(lines,widths)),lines
 out=''.join(x.ljust(width)+'\r\n'for x,width in zip(lines,widths));assert len(out)==173;return out

def arm(seconds=None):
 s=[w(':SENS:TINT:ARM:STAR:SOUR IMM'),w(':SENS:TINT:ARM:STOP:SOUR '+('IMM' if seconds is None else 'TIM'))]
 if seconds is not None:
  # Literal decimal rules from basic timer reference, not the vendor formatter.
  text=f'{seconds:.3f}' if round(seconds*100000)%100==0 else f'{seconds:.5f}'
  s+=[w(':SENS:TINT:ARM:STOP:TIM '+text)]
 s+=[q(':SENS:TINT:ARM:STAR:SOUR?','IMM'),q(':SENS:TINT:ARM:STOP:SOUR?','IMM' if seconds is None else 'TIM')]
 if seconds is not None:s+=[q(':SENS:TINT:ARM:STOP:TIM?',f'{seconds:.5E}')]
 return s

def interval_value(seconds):return float(f'{(.012345 if seconds is None else seconds+.012345):.9E}')
def tint(seconds=None,value=None):
 if value is None:value=f'{interval_value(seconds):+.9E}'
 return [w(':CONF:TINT (@1),(@2)'),*arm(seconds),w(':FORM ASC'),q(':FORM?','ASC'),q(':SYST:ERR?','0,"No error"'),q(':READ:TINT?',value)]
TI=call('CounterMeasureTimeInterval',start_channel=1,stop_channel=2)
for value in [None,.001,.00101,.09999,.1,.101,1.0,9.999,10.0]:
 case('53132a','tint-'+str(value),[call('CounterSetTimeIntervalStopDelay',seconds=value),TI],tint(value),dict(kind='quantity',value=interval_value(value),unit='Second'))
for value in [0,-.001,.00099,.001001,.099999,.10001,10.001]:
 case('53132a','delay-invalid-'+str(value),[call('CounterSetTimeIntervalStopDelay',seconds=value)],[],error='InvalidArgument')
case('53132a','timed-repeat-disable',[call('CounterSetTimeIntervalStopDelay',seconds=.00101),TI,TI,call('CounterSetTimeIntervalStopDelay',seconds=None),TI],tint(.00101)+tint(.00101)+tint(None),dict(kind='quantity',value=.012345,unit='Second'))
for command,value in [(':SENS:TINT:ARM:STAR:SOUR?','EXT'),(':SENS:TINT:ARM:STOP:SOUR?','IMM'),(':SENS:TINT:ARM:STOP:TIM?','1.000000E-02'),(':SYST:ERR?','-222,"Data out of range"')]:
 script=tint(.001)
 index=next(i for i,s in enumerate(script)if s.get('message')==command);script=script[:index+1];script[-1]['response']=value
 case('53132a','arm-mismatch-'+command,[call('CounterSetTimeIntervalStopDelay',seconds=.001),TI],script,error='Device')
for recovery,script,retains in [('Reset',[w('*RST'),q(':INIT:CONT?','0'),q(':FORM?','ASC'),q(':STAT:OPER:COND?','0')],False),('AbortAndReset',[dict(kind='clear'),w('*RST'),q(':INIT:CONT?','0'),q(':FORM?','ASC'),q(':STAT:OPER:COND?','0')],False),('DeviceClear',[dict(kind='clear')],True),('Abort',[q(':INIT:CONT?','0'),w(':ABOR'),q(':INIT:CONT?','0'),q(':STAT:OPER:COND?','0'),q(':SYST:ERR?','0,"No error"')],True)]:
 case('53132a','delay-'+recovery,[call('CounterSetTimeIntervalStopDelay',seconds=.00101),call(recovery),TI],script+tint(.00101 if retains else None),dict(kind='quantity',value=interval_value(.00101 if retains else None),unit='Second'))
# Frequency gate remains independent and neither consumes nor overwrites TINT delay.
freq=[w(':CONF:FREQ DEF,DEF,(@1)'),w(':SENS:FREQ:ARM:STAR:SOUR IMM'),w(':SENS:FREQ:ARM:STOP:SOUR TIM'),w(':SENS:FREQ:ARM:STOP:TIM 0.250'),q(':SENS:FREQ:ARM:STAR:SOUR?','IMM'),q(':SENS:FREQ:ARM:STOP:SOUR?','TIM'),q(':SENS:FREQ:ARM:STOP:TIM?','0.250'),w(':FORM ASC'),q(':FORM?','ASC'),q(':SYST:ERR?','0,"No error"'),q(':READ:FREQ?','+1.000000000E+03')]
case('53132a','freq-tint-interleave',[call('CounterSetGateTime',seconds=.25),call('CounterSetTimeIntervalStopDelay',seconds=.00101),TI,call('CounterMeasureFrequency'),TI],tint(.00101)+freq+tint(.00101),dict(kind='quantity',value=interval_value(.00101),unit='Second'))

# Sweep entry values and observed display values are independently written from the manual tables.
for seconds,text,display in [(.2,'0.2','0.2 SEC'),(.6,'0.6','0.6 SEC'),(1,'1','1.0 SEC'),(99.8,'99.8','99.8 SEC'),(100.2,'100.2','100 SEC'),(999.8,'999.8','1000 SEC'),(1000,'1000','16.7 MIN'),(1002,'1002','16.7 MIN'),(1014,'1014','16.9 MIN'),(2000,'2000','33.3 MIN'),(7920,'7920','2.2 HR'),(99999.8,'99999.8','27.8 HR'),(100000,'100000','27.8 HR'),(999999,'999999','278 HR')]:
 before=meta();after=meta(sweep=display)
 # Large span keeps every legal value below the documented span/RBW ceiling.
 before=meta(start='0.0',stop='40 000 000.0',rbw='30 KHz',vbw='30 KHz');after=meta(start='0.0',stop='40 000 000.0',rbw='30 KHz',vbw='30 KHz',sweep=display)
 case('hp3585b','sweep-'+text,[call('SpectrumAnalyzerSetSweepTime',seconds=seconds)],[status(),d6(128),raw('D7,T4',before),w('ST'+text+'SC'),status(),d6(128),raw('D7,T4',after)])
for v in [0,.1,.3,.999,99999.9,100000.2,1000000]:case('hp3585b','sweep-invalid-'+str(v),[call('SpectrumAnalyzerSetSweepTime',seconds=v)],[],error='InvalidArgument')
for rbw,seconds,ok in [('10 KHz',1,True),('30 KHz',1,True),('1 KHz',20,True),('1 KHz',20.2,False)]:
 before=meta(start='1.1',stop='1.2',rbw=rbw)
 script=[status(),d6(),raw('D7,T4',before)]
 if ok:script +=[w('ST'+str(int(seconds))+'SC'),status(),d6(128),raw('D7,T4',meta(start='1.1',stop='1.2',rbw=rbw,sweep=str(seconds)+'.0 SEC'))]
 case('hp3585b','span-bound-'+rbw+'-'+str(seconds),[call('SpectrumAnalyzerSetSweepTime',seconds=seconds)],script,error=None if ok else 'InvalidArgument')
for bits,error in [(32,12),(32,14),(8,0),(16,18),(64,17),(4,0),(1,0),(32,0)]:
 case('hp3585b','sweep-status-'+str(bits)+'-'+str(error),[call('SpectrumAnalyzerSetSweepTime',seconds=2)],[status(),d6(),raw('D7,T4',meta()),w('ST2SC'),status(),d6(bits,error)],error='Device')
case('hp3585b','sweep-inconsistent-display',[call('SpectrumAnalyzerSetSweepTime',seconds=2)],[status(),d6(),raw('D7,T4',meta()),w('ST2SC'),status(),d6(),raw('D7,T4',meta(sweep='9.0 SEC'))],error='Device')

# Explicit DM/DV reference programming; the observed range uses the same unit as REF.
for before_unit,unit,level,text,rng in [('dBm','dBV',-20,'-20','17.0'),('dBV','dBm',-10.5,'-10.5','30.0'),('dBV','dBV',-99.9,'-99.9','-3.0'),('dBV','dBV',-138,'-138','-38.0')]:
 before=meta(unit=before_unit,ref='-38.0' if level==-138 else '-10.0',rng='30.0' if before_unit=='dBm' else '17.0' if unit=='dBm' else rng)
 after=meta(unit=unit,ref=f'{level:.1f}',rng=rng)
 case('hp3585b','reference-'+before_unit+'-'+unit+'-'+text,[call('SpectrumAnalyzerSetReferenceLevel',level=level,amplitude_unit='Dbm' if unit=='dBm' else 'Dbv')],[status(),d6(128),raw('D7,T4',before),w('RL'+text+('DM' if unit=='dBm' else 'DV')),status(),d6(128),raw('D7,T4',after)])
for level in [-137.9,-100.1,.001,61,-161]:case('hp3585b','reference-invalid-'+str(level),[call('SpectrumAnalyzerSetReferenceLevel',level=level,amplitude_unit='Dbv')],[],error='InvalidArgument')
case('hp3585b','reference-wrong-unit',[call('SpectrumAnalyzerSetReferenceLevel',level=-20,amplitude_unit='Dbv')],[status(),d6(),raw('D7,T4',meta()),w('RL-20DV'),status(),d6(),raw('D7,T4',meta(ref='-20.0'))],error='Device')
case('hp3585b','reference-native-range-rejection',[call('SpectrumAnalyzerSetReferenceLevel',level=50,amplitude_unit='Dbv')],[status(),d6(),raw('D7,T4',meta()),w('RL50DV'),status(),d6(32,10)],error='Device')
for op in ['SpectrumAnalyzerFetchTrace']:
 calls=[call('SpectrumAnalyzerSetInputImpedance',ohms=50),call(op)]
 case('hp3585b','legacy-dbv-refused-'+op,calls,[status(),w('I2'),status(),status(),raw('D7,T4',meta(unit='dBV',rng='17.0'))],error='InvalidArgument')

NORMAL=['DG','AB0','MH0','TA1','TB0','TP0','OF0','NL0','CN0','CL','AR0']
TRACE=','.join(['-  42.75E-0']*1001)+'\r\n';assert len(TRACE)==12013
for unit in ['dBm','dBV','dBv']:
 m=meta(unit=unit,rng='30.0' if unit=='dBm' else '17.0',sweep='16.9 MIN')
 script=[status(),w('I2'),status(),status(),*[w(x)for x in NORMAL],raw('D7,T4',m),w('S2'),w('CQ'),w('S2'),status(8),w('CC'),d6(),raw('D7,T4',m),raw('D3,T4',TRACE,12013),raw('D7,T4',m),d6()]
 expect=dict(kind='spectrum_capture',frequencies=[950000+i*100 for i in range(1001)],amplitudes=[-42.75]*1001,start=950000,stop=1050000,rbw=1000,vbw=300,filterEnabled=True,reference=-10,dbPerDivision=5,representation='PeakBins',binWidth=100,inputImpedance=50,calibrationImpedance=50 if unit=='dBm' else None,amplitudeUnit='Dbm' if unit=='dBm' else 'Dbv',reportedSweepTime=1014)
 c=case('hp3585b','capture-'+unit,[call('SpectrumAnalyzerSetInputImpedance',ohms=50),call('SpectrumAnalyzerFetchSpectrum')],script,expect)
 if unit=='dBV':
  for label,newmeta in [('unit-drift',meta(unit='dBm',rng='17.0',sweep='16.9 MIN')),('mixed-units',m.replace('RANGE 17.0 dBV','RANGE 17.0 dBm')),('linear-unit',m.replace('dBV',' Vr'))]:
   bad=copy.deepcopy(c);bad['id']='keysight.hp3585b|G|'+label
   end=next(i for i,x in reversed(list(enumerate(bad['script'])))if x.get('message')=='D7,T4');bad['script']=bad['script'][:end+1]+[CLOSE];bad['script'][end]['response']=newmeta;bad.pop('expected');bad['expectedError']='Device' if label=='unit-drift' else 'Parse';CASES.append(bad)
# Range tables: 75-ohm half-tenth ties have two allowed nearest-tenth glyphs.
for ohms,rng in [(50,'17.0'),(75,'18.7'),(75,'18.8'),(1000000,'17.0')]:
 calls=[call('SpectrumAnalyzerSetInputImpedance',ohms=75 if ohms==1000000 else ohms)]
 script=[status(),w('I3' if ohms in (75,1000000) else 'I2'),status()]
 if ohms==1000000:calls+=[call('SpectrumAnalyzerSetInputImpedance',ohms=ohms)];script +=[status(),w('I1'),status()]
 calls +=[call('SpectrumAnalyzerSetInputRange',range=12)];script +=[status(),w('R12'),status(),raw('D7,T4',meta(unit='dBV',rng=rng))]
 case('hp3585b','range-dbv-'+str(ohms)+'-'+rng,calls,script)

for seconds,display,error in [(99.8,'100 SEC','Device'),(2,'2.1 SEC','Parse'),(.2,'0.3 SEC','Parse'),(1000,'16.75 MIN','Parse')]:
 case('hp3585b','sweep-display-grid-'+str(seconds)+'-'+display,[call('SpectrumAnalyzerSetSweepTime',seconds=seconds)],[status(),d6(),raw('D7,T4',meta()),w('ST'+('99.8' if seconds==99.8 else '0.2' if seconds==.2 else str(int(seconds)))+'SC'),status(),d6(),raw('D7,T4',meta(sweep=display))],error=error)
# D2 marker payload fixed24 chars: sign+frequency10digits+.1, amplitude sign+4columns+.2,E-0.
# Keep selected Trace B unchanged; no TA/TB/AB write appears in this oracle.
marker_dump='+  1000000.0,-  42.75E-0'
for label,relative in [('selected-B-absolute',False),('relative-A-minus-B',True)]:
 m=meta()
 if relative:m=m.replace('-42.75 dBm','-42.75 dB ')
 script=[status(),raw('D7,T4',meta()),w('DG'),w('OF0'),w('NL0'),w('CN0'),w('CL'),raw('D7,T4',m)]
 if not relative:script +=[q('D2,T6',marker_dump),status()]
 case('hp3585b','marker-'+label,[call('SpectrumAnalyzerMarkerY')],script,dict(kind='quantity',value=-42.75,unit='Dbm'),error='Device' if relative else None)

# 03585-90017 PDF150/153/221/222/268–271/277: the absolute marker owns
# the native D2 scale. Keep physical I1 and the retained dBm basis distinct.
marker_y = call('SpectrumAnalyzerMarkerY')
marker_normal = [w(command) for command in ('DG','OF0','NL0','CN0','CL')]
i1 = call('SpectrumAnalyzerSetInputImpedance', ohms=1_000_000)
def marker_setup(termination):
 calls=[];script=[]
 if termination:
  calls.append(call('SpectrumAnalyzerSetInputImpedance',ohms=termination))
  script.extend([status(),w('I2' if termination==50 else 'I3'),status()])
 calls.append(i1);script.extend([status(),w('I1'),status()])
 return calls,script

for label,term,unit,range_level,value in [
 ('uncalibrated-I1-dBV',None,'dBV','17.0',-42.75),
 ('retained-50-I1-dBV',50,'dBV','17.0',-42.75),
 ('retained-75-I1-dBV',75,'dBV','17.0',-42.75),
 ('retained-50-I1-dBm',50,'dBm','30.0',-29.75),
 ('retained-75-I1-dBm',75,'dBm','28.2',-31.5),
]:
 calls,script=marker_setup(term)
 m=meta(unit=unit,rng=range_level).replace(f'-42.75 {unit}',f'{value:.2f} {unit}')
 result=dict(kind='quantity',value=value,unit='Dbm' if unit=='dBm' else 'Dbv')
 payload=f'+  1000000.0,-{abs(value):7.2f}E-0'
 case('hp3585b','marker-'+label,[*calls,marker_y],
      [*script,status(),raw('D7,T4',m),*marker_normal,raw('D7,T4',m),q('D2,T6',payload),status()],result)
 if label in ('uncalibrated-I1-dBV','retained-75-I1-dBm'):
  trace=','.join([payload[13:]]*1001)+'\r\n'
  capture=dict(kind='spectrum_capture',frequencies=[950000+i*100 for i in range(1001)],
               amplitudes=[value]*1001,start=950000,stop=1050000,rbw=1000,vbw=300,
               filterEnabled=True,reference=-10,dbPerDivision=5,representation='PeakBins',
               binWidth=100,inputImpedance=1_000_000,calibrationImpedance=term if unit=='dBm' else None,
               amplitudeUnit=result['unit'],reportedSweepTime=1)
  case('hp3585b','matching-fetch-'+label,[*calls,call('SpectrumAnalyzerFetchSpectrum')],
       [*script,status(),*[w(command) for command in NORMAL],raw('D7,T4',m),w('S2'),w('CQ'),
        w('S2'),status(8),w('CC'),d6(),raw('D7,T4',m),raw('D3,T4',trace,12013),
        raw('D7,T4',m),d6()],capture)

calls,script=marker_setup(None)
case('hp3585b','marker-uncalibrated-I1-dBm',[*calls,marker_y],
     [*script,status(),raw('D7,T4',meta())],error='InvalidArgument')
dbv=meta(unit='dBV',rng='17.0')
for label,after in [
 ('disagrees-with-REF',dbv.replace('-42.75 dBV','-42.75 dBm')),
 ('REF-drift',meta()),
 ('relative-dB',dbv.replace('-42.75 dBV','-42.75 dB ')),
 ('linear-voltage',dbv.replace('-42.75 dBV','  0.01 Vr ')),
 ('missing-unit',dbv.replace('-42.75 dBV','-42.75    ')),
]:
 case('hp3585b','marker-'+label,[marker_y],
      [status(),raw('D7,T4',dbv),*marker_normal,raw('D7,T4',after)],error='Device')

# Decimal records must be on their native display grids before conversion, never rounded into them.
for requested,display in [(.2,'0.19 SEC'),(.2,'0.201 SEC'),(2,'2.04 SEC')]:
 case('hp3585b','sweep-exact-decimal-'+display,[call('SpectrumAnalyzerSetSweepTime',seconds=requested)],[status(),d6(),raw('D7,T4',meta()),w('ST'+('0.2' if requested==.2 else '2')+'SC'),status(),d6(),raw('D7,T4',meta(sweep=display))],error='Parse')
# CENTER/SPAN is an independent D7 presentation; an odd tenth-Hz span has half-tenth endpoints.
def center_meta(center,span='0.1',rbw='10 KHz',sweep='1.0 SEC'):
 lines=meta(rbw=rbw,sweep=sweep).split('\r\n')[:-1]
 lines[1]=f'MARKER {center} Hz'.ljust(25)
 lines[5]=f'CENTER {center} Hz'.ljust(22);lines[6]=f'SPAN {span} Hz'.ljust(20)
 assert len(lines[5])==22 and len(lines[6])==20
 out='\r\n'.join(lines)+'\r\n';assert len(out)==173;return out
for center in ['0.2','1.0','1.1','2.3','40 000 000.0']:
 for requested,valid in [(1,True),(1.2,False),(2,False)]:
  before=center_meta(center)
  steps=[status(),d6(),raw('D7,T4',before)]
  if valid:steps +=[w('ST1SC'),status(),d6(128),raw('D7,T4',before)]
  case('hp3585b','center-span-'+center+'-'+str(requested),[call('SpectrumAnalyzerSetSweepTime',seconds=requested)],steps,error=None if valid else 'InvalidArgument')
# A high absolute START/STOP pair must not lose its one-tenth-Hz span by binary subtraction.
before=meta(start='40 000 000.1',stop='40 000 000.2',rbw='10 KHz')
case('hp3585b','start-stop-large-exact-span',[call('SpectrumAnalyzerSetSweepTime',seconds=1)],[status(),d6(),raw('D7,T4',before),w('ST1SC'),status(),d6(),raw('D7,T4',before)])
# Preserve the observed native MIN resolution even when its numeric value falls below1000s.
case('hp3585b','observed-MIN-boundary-resolution',[call('SpectrumAnalyzerSetSweepTime',seconds=999.8)],[status(),d6(),raw('D7,T4',meta()),w('ST999.8SC'),status(),d6(),raw('D7,T4',meta(sweep='16.6 MIN'))])
# The75ohm half-tenth representation must not create a false binary upper-reference rejection.
before=meta(unit='dBV',ref='-11.3',rng='-11.3');after=meta(unit='dBV',ref='-1.3',rng='-11.3')
case('hp3585b','reference-75ohm-exact-upper-bound',[call('SpectrumAnalyzerSetInputImpedance',ohms=75),call('SpectrumAnalyzerSetInputRange',range=6),call('SpectrumAnalyzerSetReferenceLevel',level=-1.3,amplitude_unit='Dbv')],[status(),w('I3'),status(),status(),w('R06'),status(),raw('D7,T4',before),status(),d6(),raw('D7,T4',before),w('RL-1.3DV'),status(),d6(),raw('D7,T4',after)])

# Existing setters must compare their independent native CENTER/SPAN record on exact grids too.
for operation,args,wire,center,span in [
 ('SpectrumAnalyzerSetSpan',dict(hz=1),'FS1HZ','1.4','1.0'),
 ('SpectrumAnalyzerSetStartFrequency',dict(hz=.9),'FA0.9HZ','1.4','1.0'),
 ('SpectrumAnalyzerSetStopFrequency',dict(hz=1.9),'FB1.9HZ','1.4','1.0'),
 ('SpectrumAnalyzerSetFrequencyRange',dict(start_hz=.9,stop_hz=1.9),None,'1.4','1.0'),
 ('SpectrumAnalyzerSetCenterFrequency',dict(hz=2),'CF2HZ','2.0','0.1')]:
 writes=[w(wire)] if wire else [w('FA0.9HZ'),w('FB1.9HZ')]
 case('hp3585b','existing-setting-exact-'+operation,[call(operation,**args)],[status(),*writes,status(),raw('D7,T4',center_meta(center,span))])

# Native D7 requires a numeric level between each label and absolute unit.
# Keep the complete fixed-width frame; missing numbers must be Parse before ST.
for unit in ['dBm','dBV']:
 for field,width,prefix in [(0,14,'REF'),(3,15,'RANGE')]:
  lines=meta(unit=unit,rng='30.0' if unit=='dBm' else '17.0').split('\r\n')
  lines[field]=(prefix+' '+unit).ljust(width)
  malformed='\r\n'.join(lines);assert len(malformed)==173
  case('hp3585b','missing-'+prefix.lower()+'-number-'+unit,[call('SpectrumAnalyzerSetSweepTime',seconds=2)],
       [status(),d6(),raw('D7,T4',malformed)],error='Parse')
# A precise sub-100s observation cannot validate a different >=100s setting.
# The existing100.2→100SEC case separately proves accepted coarse readback.
for seconds,text,display,ok in [(100,'100','99.8 SEC',False),(100.2,'100.2','99.8 SEC',False),
                                (100,'100','100 SEC',True),(99.8,'99.8','100 SEC',False)]:
 case('hp3585b','sweep-exact-boundary-'+text+'-'+display.replace(' ','-'),
      [call('SpectrumAnalyzerSetSweepTime',seconds=seconds)],
      [status(),d6(),raw('D7,T4',meta()),w('ST'+text+'SC'),status(),d6(),raw('D7,T4',meta(sweep=display))],
      error=None if ok else 'Device')

out=dict(schemaVersion=1,contractMajor=1,description='Independent manual-derived counter/spectrum corrections; synthetic only. See spec/counter-spectrum-gaps.md.',cases=CASES)
import runpy
out,_ = runpy.run_path(str(Path(__file__).with_name('migrate-procedure-oracles.py')))['migrate'](out)
(ROOT/'validation/gap-cases.json').write_text(json.dumps(out,indent=2)+'\n')
print('PASS authored',len(CASES),'manual-derived gap cases')
