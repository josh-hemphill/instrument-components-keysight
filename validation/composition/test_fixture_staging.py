import unittest
from fixture_staging import stage_csharp_program,stage_csharp_helper,stage_rust_helper

class Staging(unittest.TestCase):
    def test_every_original_procedure_entrypoint_runs_once_inside_the_vendor_namespace(self):
        source='using System;\nawait ProcedureProof.RunAsync();\nawait ProcedureBudgetProof.RunAsync();\nawait Proof.Run();\ninternal static class Proof {}\n'
        actual=stage_csharp_program(source,'keysight')
        self.assertTrue(actual.startswith('namespace CompositionProof.Keysight;'))
        for call in ['await ProcedureProof.RunAsync();','await ProcedureBudgetProof.RunAsync();','await Proof.Run();']:self.assertEqual(1,actual.count(call))
        self.assertLess(actual.index('class PackageProofEntrypoint'),actual.index('await ProcedureProof'))
    def test_unrecognized_top_level_execution_is_refused_instead_of_dropped(self):
        with self.assertRaises(ValueError):stage_csharp_program('Console.WriteLine("must run");\ninternal static class Proof {}','tektronix')
        with self.assertRaises(ValueError):stage_csharp_helper('namespace Wrong;\nclass Fixture {}','tektronix')
    def test_procedure_corpora_are_vendor_specific_in_both_languages(self):
        self.assertIn('ProcedureKeysight.GeneratedCases',stage_csharp_helper('class Fixture { object Case=ProcedureDrivers.GeneratedCases.All; }','keysight'))
        text='include!("../../../generated/procedure/cases.rs");\nuse crate::Script;'
        actual=stage_rust_helper(text,'tektronix');self.assertIn('../../generated/tektronix-procedure-cases.rs',actual);self.assertIn('crate::tektronix::Script',actual)

if __name__=='__main__':unittest.main()
