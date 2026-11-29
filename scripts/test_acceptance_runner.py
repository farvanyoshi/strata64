#!/usr/bin/env python3
"""Independent process/file tests for durable acceptance prefixes."""
import io,json,subprocess,sys,tempfile,unittest
from pathlib import Path
from acceptance_runner import Runner,build_configuration,tool_description,tools_identity
class ResumeTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.root=Path(self.temp.name)
        subprocess.run(['git','init','-q'],cwd=self.root,check=True)
        (self.root/'build').mkdir();(self.root/'input.rs').write_text('immutable')
        self.commands=[]
        for i in range(2):
            source=f"from pathlib import Path\np=Path('build/count{i}')\np.write_text(str(int(p.read_text())+1) if p.exists() else '1')\nprint('stage {i} passed')\nPath('build/unit-report.json').write_text('{i}')\n"
            if i==1:source="from pathlib import Path\nimport sys\nif not Path('build/allow').exists():sys.exit(7)\n"+source
            p=self.root/f'step{i}.py';p.write_text(source);self.commands.append([sys.executable,p.name])
    def tearDown(self):self.temp.cleanup()
    def runner(self,resume=False,tools=None):return Runner(self.root,self.commands,resume,tool_identity={} if tools is None else tools,output=io.BytesIO())
    def failed_prefix(self):
        with self.assertRaises(subprocess.CalledProcessError):self.runner().run()
        checkpoint=json.loads((self.root/'build/acceptance-checkpoints/prefix.json').read_text())
        self.assertFalse(checkpoint['complete']);self.assertEqual(len(checkpoint['records']),1)
        self.assertFalse((self.root/'build/acceptance-report.json').exists())
    def test_resume_reuses_only_verified_prefix_and_reconstructs_log(self):
        self.failed_prefix();(self.root/'build/allow').touch()
        runner=self.runner(True);self.assertEqual(runner.reused,1)
        self.assertEqual(len(runner.run()),2)
        self.assertEqual((self.root/'build/count0').read_text(),'1')
        self.assertEqual(runner.output.getvalue().count(b'stage 0 passed'),1)
        self.assertEqual(runner.output.getvalue().count(b'stage 1 passed'),1)
    def test_source_tool_log_artifact_and_shape_mutations_invalidate(self):
        mutations=[
            lambda:(self.root/'input.rs').write_text('changed'),
            lambda:(self.root/'build/unit-report.json').write_text('forged'),
            lambda:(self.root/'build/acceptance-checkpoints/00.log').write_text('forged'),
            lambda:(self.root/'build/acceptance-checkpoints/prefix.json').write_text('{}'),
        ]
        for mutate in mutations:
            self.failed_prefix();mutate();self.assertEqual(self.runner(True).reused,0)
            (self.root/'input.rs').write_text('immutable')
        self.failed_prefix();self.assertEqual(self.runner(True,{'tool':'new'}).reused,0)
    def test_missing_artifact_and_log_invalidate(self):
        self.failed_prefix();(self.root/'build/unit-report.json').unlink();self.assertEqual(self.runner(True).reused,0)
        self.failed_prefix();(self.root/'build/acceptance-checkpoints/00.log').unlink();self.assertEqual(self.runner(True).reused,0)
    def test_no_old_final_report_survives_failed_attempt(self):
        (self.root/'build/acceptance-report.json').write_text('{"passed":true}')
        self.failed_prefix()
    def test_complete_prefix_still_does_not_publish_final_approval(self):
        (self.root/'build/allow').touch();self.runner().run()
        runner=self.runner(True);self.assertEqual(runner.reused,2);self.assertEqual(len(runner.run()),2)
        self.assertFalse((self.root/'build/acceptance-report.json').exists())
    def test_build_configuration_tracks_changed_options_without_exposing_values(self):
        from unittest.mock import patch
        with patch.dict('os.environ',{'CARGO_PROFILE_DEV_OVERFLOW_CHECKS':'true','CPATH':'/private/include'}):
            before=build_configuration()
        with patch.dict('os.environ',{'CARGO_PROFILE_DEV_OVERFLOW_CHECKS':'false','CPATH':'/private/include'}):
            after=build_configuration()
        self.assertNotEqual(before,after)
        self.assertNotIn('/private/include',str(before))
        self.assertEqual(len(before['CPATH']),64)
    def test_tool_identity_probes_are_repeatable_and_fail_closed(self):
        from unittest.mock import patch
        self.assertEqual(tools_identity(),tools_identity())
        with patch('acceptance_runner.subprocess.run',return_value=subprocess.CompletedProcess([], -6,b'version',b'volatile panic')):
            with self.assertRaisesRegex(RuntimeError,'tool identity probe failed'):
                tool_description('broken-tool',['--version'])
    def test_additional_tool_inputs_bind_prefix_and_preflight(self):
        from unittest.mock import patch
        provider={'digest':'before'}

        def probe():
            if provider['digest'] is None:
                raise RuntimeError('missing tool')
            return {'native_frontend_inputs':dict(provider)}

        with patch('acceptance_runner.tools_identity',side_effect=dict):
            def runner(resume):
                return Runner(self.root,self.commands,resume,output=io.BytesIO(),additional_tools=probe)

            with self.assertRaises(subprocess.CalledProcessError):
                runner(False).run()
            self.assertEqual(runner(True).reused,1)
            provider['digest']='after'
            self.assertEqual(runner(True).reused,0)
            final=self.root/'build/acceptance-report.json'
            final.write_text('{"passed":true}')
            provider['digest']=None
            with self.assertRaisesRegex(RuntimeError,'missing tool'):
                runner(True)
            self.assertFalse(final.exists())
    def test_new_command_invalidates(self):
        self.failed_prefix();self.commands.append([sys.executable,'-c','pass'])
        self.assertEqual(self.runner(True).reused,0)
    def test_source_changed_by_stage_cannot_be_checkpointed(self):
        self.commands=[[sys.executable,'-c',"from pathlib import Path;Path('input.rs').write_text('changed')"]]
        with self.assertRaisesRegex(AssertionError,'source changed'):self.runner().run()
        self.assertFalse((self.root/'build/acceptance-checkpoints/prefix.json').exists())
    def test_real_interrupt_retains_only_completed_stage(self):
        import signal,time
        commands=[self.commands[0],[sys.executable,'-c',"from pathlib import Path;import time;Path('build/started').touch();time.sleep(30)"]]
        driver=self.root/'driver.py'
        driver.write_text("import sys;sys.path.insert(0,"+repr(str(Path(__file__).resolve().parent))+")\nfrom acceptance_runner import Runner\nRunner('.',"+repr(commands)+",tool_identity={}).run()\n")
        child=subprocess.Popen([sys.executable,driver.name],cwd=self.root,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            deadline=time.monotonic()+5
            while not (self.root/'build/started').exists() and time.monotonic()<deadline:time.sleep(.01)
            self.assertTrue((self.root/'build/started').exists())
            child.send_signal(signal.SIGINT);self.assertNotEqual(child.wait(timeout=5),0)
            self.commands=commands
            self.assertEqual(self.runner(True).reused,1)
        finally:
            if child.poll() is None:child.kill();child.wait()
if __name__=='__main__':unittest.main()
