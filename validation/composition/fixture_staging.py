"""Stage the exact locked vendor procedure suites into isolated namespaces."""
import re


def rename_csharp(text,vendor):
    name=vendor.title()
    for prefix in ['Generated','Extended','Gap','Procedure']:
        text=text.replace(prefix+'Drivers.',prefix+name+'.')
    return text


def stage_csharp_program(text,vendor):
    lines=text.splitlines(keepends=True);boundary=None
    for index,line in enumerate(lines):
        if re.match(r'^(?:(?:public|internal|file|static|partial|sealed|abstract)\s+)*(?:class|struct|record|interface|enum)\b',line):
            boundary=index;break
    if boundary is None:raise ValueError('Vendor fixture requires a declared entrypoint type')
    header=[];calls=[]
    for line in lines[:boundary]:
        stripped=line.strip()
        if not stripped or stripped.startswith(('using ','//','#')):header.append(line);continue
        if re.fullmatch(r'await\s+[A-Za-z_][A-Za-z0-9_.]*\(\);',stripped):calls.append(stripped);continue
        raise ValueError('Unsupported vendor entrypoint; preserve its execution explicitly: '+stripped)
    if not calls:raise ValueError('Vendor fixture has no executed entrypoints')
    body='namespace CompositionProof.'+vendor.title()+';\n'+''.join(header)+''.join(lines[boundary:])
    body+='\ninternal static class PackageProofEntrypoint { internal static async System.Threading.Tasks.Task RunAsync() {\n'+'\n'.join(calls)+'\n} }\n'
    return rename_csharp(body,vendor)


def stage_csharp_helper(text,vendor):
    if re.search(r'^\s*namespace\s',text,re.M):raise ValueError('Vendor helper namespace requires explicit staging')
    return rename_csharp('namespace CompositionProof.'+vendor.title()+';\n'+text,vendor)


def stage_rust_helper(text,vendor):
    text=text.replace('crate::','crate::'+vendor+'::')
    for kind in ['extended','gaps','procedure']:
        text=text.replace('../../../generated/'+kind+'/cases.rs','../../generated/'+vendor+'-'+{'gaps':'gap'}.get(kind,kind)+'-cases.rs')
    return text
