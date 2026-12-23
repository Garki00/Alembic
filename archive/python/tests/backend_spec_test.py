import ast
import unittest
from pathlib import Path


class BackendSpecTest(unittest.TestCase):
    def test_directory_picker_dependencies_are_bundled(self):
        spec = Path(__file__).resolve().parents[1] / "packaging" / "backend.spec"
        tree = ast.parse(spec.read_text(encoding="utf-8-sig"))
        analysis = next(node for node in ast.walk(tree)
                        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)
                        and node.func.id == "Analysis")
        options = {arg.arg: arg.value for arg in analysis.keywords}
        excluded = ast.literal_eval(options["excludes"])
        self.assertNotIn("tkinter", excluded)
        self.assertNotIn("_tkinter", excluded)
