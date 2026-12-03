"""A part's Inventor appearance becomes the colour of its component (docs/inventor/MAPPING.md
"Appearance: the part's colour"): for a part alone and for the parts of an assembly (a plan
made by hand of two fixture parts, as tests/test_assembly_design.py), on the command line and
through the installed plugin, read back from the design SolidCraft opens (`appearance.chain`).
Needs the built `autodesk2sc` and solidcraft-cli; the plugin's tests also the built plugin
(out/autodesk-import.zip, or the file PLUGIN_ZIP names), installed into a plugins folder of
the test's own."""
import json, os, shutil, subprocess, sys, tempfile, unittest, zipfile
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
import autodesk2sc

FIX = os.path.join(ROOT, 'tests', 'fixtures')
ZIP = os.environ.get('PLUGIN_ZIP') or os.path.join(ROOT, 'out', 'autodesk-import.zip')
# what the fixtures' files define (the style node of the active appearance: diffuse colour, alpha)
GREY = {'color': [191, 191, 191], 'name': 'Vorgabe', 'opacity': 1.0}
CHERRY = {'color': [255, 173, 105], 'name': 'Cherry - Natural Low Gloss', 'opacity': 1.0}
BIRCH = {'color': [255, 255, 255], 'name': 'Birke - natur - poliert', 'opacity': 1.0}


def tool(*args):
    return subprocess.run([autodesk2sc.tool()] + list(args), capture_output=True, text=True)


def chain(base, design, target, before=()):
    """The look chain SolidCraft gives for `target` of `design` (a design file, or None after
    the commands `before`): which step is active and its look."""
    script = list(before) + [{'command': 'appearance.chain', 'params': {'target': target}}]
    with tempfile.NamedTemporaryFile('w', suffix='.json', delete=False) as f:
        json.dump(script, f)
    try:
        run = subprocess.run(base + ['run', f.name] + (['--in', design] if design else []) + ['--results', '--quiet'], capture_output=True, text=True)
    finally:
        os.unlink(f.name)
    if run.returncode: raise AssertionError((run.stderr or run.stdout).strip()[-600:])
    replies = json.loads(run.stdout)
    got = replies[-1]
    look = next(s['look'] for s in got['steps'] if s['step'] == got['active'])
    return got['active'], look, replies


def document(design):
    with zipfile.ZipFile(design) as z:
        return json.loads(z.read('document.json'))


class CommandLine(unittest.TestCase):
    def test_the_reader_prints_what_the_file_defines(self):
        got = json.loads(tool(os.path.join(FIX, 'verbinder copy.ipt'), '--appearance').stdout)
        self.assertEqual(got, {'name': 'Vorgabe', 'color': '#bfbfbf', 'opacity': 1.0, 'texture': None, 'found_by': 'name'})
        wood = json.loads(tool(os.path.join(FIX, 'bar.ipt'), '--appearance').stdout)
        self.assertEqual((wood['name'], wood['color'], wood['found_by']), ('Cherry - Natural Low Gloss', '#ffad69', 'name'))
        self.assertTrue(wood['texture'].endswith('.png'))

    def test_a_part_opens_with_its_appearance_as_its_components_look(self):
        with tempfile.TemporaryDirectory() as out:
            run = tool(os.path.join(FIX, 'bar.ipt'), '-o', out, '--emit', 'document')
            design = os.path.join(out, 'bar.sc')
            self.assertTrue(os.path.exists(design), run.stdout + run.stderr)
            d = document(design)
            self.assertEqual(d['appearances']['components'], {str(d['components'][0]['id']): CHERRY})
            body = json.loads(subprocess.run([autodesk2sc.CLI, 'eval', design], capture_output=True, text=True).stdout)['bodies'][0]['name']
            active, look, _ = chain([autodesk2sc.CLI], design, {'body': body})
            self.assertEqual((active, look), ('component', {'color': '#ffad69', 'name': CHERRY['name'], 'opacity': 1.0}))
            with open(os.path.join(out, 'bar.report.json'), encoding='utf-8') as f:
                self.assertEqual(json.load(f)['appearance']['color'], '#ffad69')
            # the command script sets none; its report says what the file gives all the same
            told = json.loads(tool(os.path.join(FIX, 'bar.ipt'), '--json', '--no-run').stdout)
            self.assertEqual(told['appearance']['name'], CHERRY['name'])
            self.assertNotIn('appearance', json.dumps(told['commands']))

    def assembly(self, *more):
        plan = {'parts': {'bar': os.path.join(FIX, 'bar.ipt'), 'seit': os.path.join(FIX, 'seitenteil.ipt'), 'verb': os.path.join(FIX, 'verbinder copy.ipt')},
                'assemblies': [{'name': 'top', 'occurrences': [
                    {'name': 'bar:1', 'part': 'bar', 'grounded': True},
                    {'name': 'bar:2', 'part': 'bar', 'translation_mm': [0, 0, 500]},
                    {'name': 'seitenteil:1', 'part': 'seit', 'translation_mm': [0, 0, 1000]},
                    {'name': 'verbinder:1', 'part': 'verb', 'translation_mm': [0, 0, 1500]}]}]}
        with tempfile.TemporaryDirectory() as out:
            with open(os.path.join(out, 'top.json'), 'w', encoding='utf-8') as f: json.dump(plan, f)
            run = tool(os.path.join(out, 'top.json'), '--plan', '-o', out, *more)
            design = os.path.join(out, 'top.sc')
            with open(os.path.join(out, 'top.document.json'), encoding='utf-8') as f: written = json.load(f)
            names = {c['name']: str(c['id']) for c in written['components']}
            looks = written['appearances']['components']
            self.assertEqual({n: looks.get(i) for n, i in names.items()}, {'top': None, 'bar': CHERRY, 'seitenteil': BIRCH, 'verbinder copy': GREY}, run.stdout + run.stderr)
            with open(os.path.join(out, 'top.report.json'), encoding='utf-8') as f: report = json.load(f)
            items = [l for l in report['loss'] if l['code'].startswith('appearance')]
            self.assertEqual(len(items), 1)
            self.assertTrue(items[0]['message'].startswith('3 parts have the colour of their Inventor appearance, read from each part\'s file'), items[0]['message'])
            self.assertIn('"Vorgabe" (#bfbfbf) × 1', items[0]['message'])
            if os.path.exists(design):
                # every placement of a part shows its part's look
                opened = document(design)
                self.assertEqual(opened['appearances']['components'], looks)
                bodies = json.loads(subprocess.run([autodesk2sc.CLI, 'eval', design], capture_output=True, text=True).stdout)['bodies']
                seen = sorted(chain([autodesk2sc.CLI], design, {'body': b['name']})[1]['color'] for b in bodies)
                self.assertEqual(seen, ['#bfbfbf', '#ffad69', '#ffad69', '#ffffff'])
            return os.path.exists(design)

    def test_each_part_of_an_assembly_has_its_parts_appearance(self):
        self.assertTrue(self.assembly())

    def test_the_plugins_route_writes_the_same_for_an_assembly(self):
        self.assembly('--as-plugin')


@unittest.skipUnless(shutil.which(autodesk2sc.CLI) and os.path.exists(ZIP), 'needs solidcraft-cli and the built plugin (tools/package-plugin.sh)')
class ThroughThePlugin(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.mkdtemp()
        cls.base = [autodesk2sc.CLI, '--plugins-dir', os.path.join(cls.folder, 'plugins'), '--keep-plugin-approvals']
        os.makedirs(os.path.join(cls.folder, 'plugins'))
        def call(params):
            r = subprocess.run(cls.base + ['exec', 'plugin.install', json.dumps(params)], capture_output=True, text=True)
            if r.returncode: raise RuntimeError('plugin.install: ' + (r.stderr or r.stdout).strip()[:300])
            return json.loads(r.stdout)
        dry = call({'path': ZIP, 'dry_run': True})
        call({'path': ZIP, 'approval': dry['approval'], 'archive': dry['archive'], 'approve': {'input_folder': True}})
        cls.part = os.path.join(cls.folder, 'verbinder copy.ipt')
        shutil.copyfile(os.path.join(FIX, 'verbinder copy.ipt'), cls.part)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.folder, ignore_errors=True)

    def imported(self, options):
        """The component's look in the design the plugin gives, and the report's items."""
        before = [{'command': 'file.import', 'params': {'path': self.part, 'options': options}}]
        active, look, replies = chain(self.base, None, {'component': 'verbinder copy'}, before)
        return active, look, (replies[0].get('loss_report') or {}).get('items') or []

    def test_the_part_has_its_appearance_and_the_report_says_so(self):
        active, look, items = self.imported({})
        self.assertEqual((active, look), ('component', {'color': '#bfbfbf', 'name': 'Vorgabe', 'opacity': 1.0}))
        told = [i for i in items if i['code'] == 'appearance']
        self.assertEqual(len(told), 1)
        self.assertEqual(items.index(told[0]), 1)
        self.assertTrue(told[0]['message'].startswith('The part\'s component has the colour of the Inventor appearance "Vorgabe" (#bfbfbf), read from the file.'), told[0]['message'])
        # the exact body holds it too
        active, look, items = self.imported({'content': 'exact'})
        self.assertEqual((active, look['color']), ('component', '#bfbfbf'))

    def test_the_colours_of_the_import_result_take_its_place(self):
        active, look, items = self.imported({'status_colors': True})
        self.assertEqual(active, 'component')
        self.assertTrue(look['name'].startswith('Inventor import: '), look)
        codes = [i['code'] for i in items]
        self.assertEqual(codes[1:3], ['status-colors', 'appearance'])
        self.assertTrue(items[2]['message'].startswith('Not shown while the option "Colour by import result" is on'), items[2]['message'])


if __name__ == '__main__':
    unittest.main()
