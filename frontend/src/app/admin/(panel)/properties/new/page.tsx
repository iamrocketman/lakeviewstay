import { PageHeader } from "@/components/admin/kit";
import { PropertyForm } from "../PropertyForm";

export const metadata = { title: "Add property" };

export default function Page() {
  return (
    <div className="max-w-5xl">
      <PageHeader title="Add property" description="After creating it you can upload photos and connect the Airbnb calendar." />
      <PropertyForm />
    </div>
  );
}
